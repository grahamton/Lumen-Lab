//! End-to-end headless GPUI click/drag/scroll integration tests for [`ControlsShell`]
//! mounted inside the exact side-by-side `flex().flex_row().size_full()` workspace layout.

use gpui_kit::base::Root;
use gpui_kit::component::button::Button;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, PlatformInput,
    Render, ScrollDelta, Styled as _, TestAppContext, Window, div, point, px, size,
};
use lumenlab_core::{AppState, GeneratorType, HitPart, Mover, create_starter_state};
use lumenlab_ui::{
    AppStoreEntity, CONTEXT_WORKSPACE, CONTEXT_WORKSPACE_EDITING, ControlsShell,
    PictureHandlesOverlay, Redo, SIDEBAR_WIDTH_PX, SelectCorner1, SliderBank, ToggleFreeze, Undo,
    bind_lumen_keys, init_lumen_ui, palette, render_param_fader,
};

struct TestWorkspace {
    store: Entity<AppStoreEntity>,
    sidebar: Entity<ControlsShell>,
}

impl TestWorkspace {
    fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        let sidebar = cx.new(|cx| ControlsShell::new(store.clone(), cx));
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self { store, sidebar }
    }
}

impl Render for TestWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let controls_open = self.store.read(cx).state.ui.controls_open;
        let mut root = div()
            .id("lumen-workspace-root")
            .size_full()
            .flex()
            .flex_row()
            .overflow_hidden()
            .bg(palette::canvas_black());

        if controls_open {
            root = root.child(
                div()
                    .w(px(SIDEBAR_WIDTH_PX))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(self.sidebar.clone()),
            );
        }

        root.child(
            div()
                .id("lumen-canvas-stage")
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .overflow_hidden(),
        )
    }
}

#[gpui_kit::test]
fn sidebar_buttons_knobs_sliders_switches_tabs_and_scroll_work(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);

    let store = cx.new(|_| AppStoreEntity::new(create_starter_state()));
    let store_for_win = store.clone();

    let handle = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let workspace = cx.new(|cx| TestWorkspace::new(store_for_win, cx));
        Root::new(workspace, window, cx)
    });

    // 0. Verify non-collapsed layout of sidebar, scroll body, InfoBar, and Footer
    let (info_bounds, freeze_bounds) = cx
        .update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let sidebar_bounds = window.find("lumen-controls-sidebar").bounds();
            let scroll_bounds = window.find("sidebar-scroll-body").bounds();
            let info_bounds = window.find("sidebar-info-bar").bounds();
            let freeze_bounds = window.find("footer-freeze-btn").bounds();
            assert!(
                f32::from(sidebar_bounds.size.height) >= 700.0,
                "sidebar should fill window height, got {:?}",
                sidebar_bounds
            );
            assert!(
                f32::from(scroll_bounds.size.height) > 300.0,
                "sidebar-scroll-body must have positive non-collapsed height, got {:?}",
                scroll_bounds
            );
            assert!(
                info_bounds.top() >= scroll_bounds.bottom(),
                "InfoBar must sit below sidebar-scroll-body without overlap"
            );
            assert!(
                freeze_bounds.top() >= info_bounds.bottom(),
                "Footer must sit below InfoBar without clipping"
            );
            (info_bounds, freeze_bounds)
        })
        .unwrap();

    // 1. Click generator buttons
    for (btn_id, expected) in [
        ("gen-vor", GeneratorType::Voronoi),
        ("gen-grid", GeneratorType::Grid),
        ("gen-liq", GeneratorType::Liquid),
        ("gen-pla", GeneratorType::Plasma),
        ("gen-fra", GeneratorType::Fractal),
        ("gen-gat", GeneratorType::Gates),
    ] {
        cx.update_window(handle.into(), |_, window, cx| {
            window.click(btn_id, cx);
        })
        .unwrap();
        cx.update(|cx| {
            assert_eq!(
                store.read(cx).state.generator.generator_type,
                expected,
                "clicking {btn_id} should switch generator to {expected:?}"
            );
        });
    }

    // 2. Drag `RotaryKnob` (Zoom) upward and verify transforms.scale increases
    //    (Each `cx.update_window` flushes GPUI's `cx.emit` effect queue just like OS events.)
    let initial_scale = cx.update(|cx| store.read(cx).state.transforms.scale);
    cx.update_window(handle.into(), |_, window, cx| {
        let knob_bounds = window.find("knob-zoom").bounds();
        let dial_center = point(knob_bounds.center().x, knob_bounds.top() + px(22.0));
        window.drag(
            dial_center,
            point(dial_center.x, dial_center.y - px(60.0)),
            cx,
        );
    })
    .unwrap();
    cx.update(|cx| {
        let dragged_scale = store.read(cx).state.transforms.scale;
        assert!(
            dragged_scale > initial_scale + 0.05,
            "dragging knob-zoom upward should increase scale ({initial_scale} -> {dragged_scale})"
        );
    });

    // 3. Drag `LumenSlider` inside the Shape tab (`symmetry.slices`)
    //    Verify slider row has positive height and dragging updates `symmetry.slices`.
    let slices_before = cx.update(|cx| store.read(cx).state.symmetry.slices);
    cx.update_window(handle.into(), |_, window, cx| {
        let row_bounds = window.find("param-symmetry.slices").bounds();
        assert!(
            f32::from(row_bounds.size.height) >= 30.0,
            "LumenParamRow + LumenSlider must have non-zero height, got {:?}",
            row_bounds
        );
        let track_y = row_bounds.bottom() - px(11.0);
        let from_pt = point(row_bounds.left() + px(24.0), track_y);
        let to_pt = point(row_bounds.right() - px(16.0), track_y);
        window.drag(from_pt, to_pt, cx);
    })
    .unwrap();
    cx.update(|cx| {
        let slices_after = store.read(cx).state.symmetry.slices;
        assert_ne!(
            slices_after, slices_before,
            "dragging param-symmetry.slices slider should update symmetry.slices"
        );
    });

    // 4. Toggle `gpui-component` Switch (`geo-mirror-switch` -> symmetry.enabled)
    let sym_before = cx.update(|cx| store.read(cx).state.symmetry.enabled);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("geo-mirror-switch", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(
            store.read(cx).state.symmetry.enabled,
            !sym_before,
            "clicking geo-mirror-switch should flip symmetry.enabled"
        );
    });

    // 5. Scroll the open tab: InfoBar & Footer stay fixed.
    cx.update_window(handle.into(), |_, window, cx| {
        window.scroll(
            "sidebar-scroll-body",
            ScrollDelta::Pixels(point(px(0.0), px(-300.0))),
            cx,
        );
        assert_eq!(window.find("sidebar-info-bar").bounds(), info_bounds);
        assert_eq!(window.find("footer-freeze-btn").bounds(), freeze_bounds);
    })
    .unwrap();

    // Every tab mounts its own controls, fully inside the sidebar.
    for (tab, probe) in [
        (1usize, "color-invert-switch"),
        (2, "fx-audio-switch"),
        (3, "motion-flux-switch"),
        (4, "preset-save-look-btn"),
        (5, "output-window-toggle-btn"),
        (0, "geo-mirror-switch"),
    ] {
        cx.update_window(handle.into(), |_, window, cx| {
            window.within("section-tabs").click(tab, cx);
        })
        .unwrap();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let bounds = window.find(probe).bounds();
            assert!(
                window.find(probe).visible() && bounds.right() <= px(SIDEBAR_WIDTH_PX),
                "tab {tab} should show {probe} inside the sidebar, got {bounds:?}"
            );
        })
        .unwrap();
    }

    cx.update_window(handle.into(), |_, window, cx| {
        window.within("section-tabs").click(1usize, cx);
    })
    .unwrap();
    let invert_before = cx.update(|cx| store.read(cx).state.effects.invert);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("color-invert-switch", cx);
    })
    .unwrap();
    cx.update(|cx| {
        let s = &store.read(cx).state;
        assert!((s.effects.invert - invert_before).abs() > 0.5);
        assert_eq!(s.ui.last_active_section, "color", "open tab is remembered");
    });

    // 6. Click `SURPRISE ME`, then `Undo` and `Redo` header buttons
    let (before_surprise, before_undo_len) = cx.update(|cx| {
        let s = &store.read(cx).state;
        (s.generator.generator_type, s.history.undo_len())
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("sidebar-surprise-btn", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            store.read(cx).state.history.undo_len() > before_undo_len,
            "SURPRISE ME should push an undo step"
        );
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("hdr-undo", cx);
    })
    .unwrap();
    cx.update(|cx| {
        let s = &store.read(cx).state;
        assert_eq!(
            s.generator.generator_type, before_surprise,
            "Undo header button should restore previous generator"
        );
        assert!(s.history.can_redo());
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.click("hdr-redo", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert!(
            !store.read(cx).state.history.can_redo(),
            "Redo header button should re-apply undone state"
        );
    });

    // 7. Click `FREEZE` footer button
    let pause_before = cx.update(|cx| store.read(cx).state.ui.global_pause);
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("footer-freeze-btn", cx);
    })
    .unwrap();
    cx.update(|cx| {
        assert_eq!(
            store.read(cx).state.ui.global_pause,
            !pause_before,
            "FREEZE footer button should toggle global_pause"
        );
    });
}

/// Focusable stand-in for the app root: same key contexts, counts the actions it receives.
struct KeyRoot {
    focus: FocusHandle,
    context: &'static str,
    hits: Vec<&'static str>,
}

impl Render for KeyRoot {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("key-root")
            .size_full()
            .track_focus(&self.focus)
            .key_context(self.context)
            .on_action(cx.listener(|this, _: &Undo, _, _| this.hits.push("undo")))
            .on_action(cx.listener(|this, _: &Redo, _, _| this.hits.push("redo")))
            .on_action(cx.listener(|this, _: &ToggleFreeze, _, _| this.hits.push("freeze")))
            .on_action(cx.listener(|this, _: &SelectCorner1, _, _| this.hits.push("corner")))
            .child(
                Button::new("plain-btn")
                    .label("Button")
                    .on_click(cx.listener(|this, _, _, _| {
                        this.hits.push("click");
                    })),
            )
    }
}

#[gpui_kit::test]
fn shortcuts_reach_the_root_in_both_contexts_and_after_a_button_click(cx: &mut TestAppContext) {
    cx.update(|cx| {
        init_lumen_ui(cx);
        bind_lumen_keys(cx);
    });
    for (context, expected) in [
        (
            CONTEXT_WORKSPACE,
            vec!["click", "freeze", "undo", "redo", "redo"],
        ),
        (
            CONTEXT_WORKSPACE_EDITING,
            vec!["click", "freeze", "undo", "redo", "redo", "corner"],
        ),
    ] {
        let mut root = None;
        let handle = cx.open_window(size(px(400.0), px(300.0)), |window, cx| {
            let view = cx.new(|cx| KeyRoot {
                focus: cx.focus_handle(),
                context,
                hits: Vec::new(),
            });
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            root = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("plain-btn", cx);
            let modifier = if cfg!(target_os = "macos") {
                "cmd"
            } else {
                "ctrl"
            };
            for key in ["space", "MOD-z", "MOD-shift-z", "MOD-y", "1"] {
                window.press(&key.replace("MOD", modifier), cx);
            }
        })
        .unwrap();
        cx.update(|cx| assert_eq!(root.unwrap().read(cx).hits, expected, "context {context}"));
    }
}

/// The live picture with its handles, 800 by 600 and without a sidebar.
struct PictureStage {
    focus: FocusHandle,
    handles: Entity<PictureHandlesOverlay>,
}

impl Render for PictureStage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("lumen-canvas-stage")
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .child(self.handles.clone())
    }
}

#[gpui_kit::test]
fn a_slider_can_hit_and_spin(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);
    let store = cx.new(|_| AppStoreEntity::new(create_starter_state()));
    let for_window = store.clone();
    let handle = cx.open_window(size(px(1280.0), px(900.0)), |window, cx| {
        let workspace = cx.new(|cx| TestWorkspace::new(for_window, cx));
        Root::new(workspace, window, cx)
    });
    let click = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click(id, cx);
        })
        .unwrap();
    };
    let mover = |cx: &mut TestAppContext| {
        cx.update(|cx| store.read(cx).state.movers.get("generator.param1"))
    };
    let value = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.generator.param1);

    let chosen = value(cx);
    assert_eq!(mover(cx), None);
    click(cx, "move-generator.param1");
    assert_eq!(mover(cx), None);
    click(cx, "mover-hit");
    assert_eq!(mover(cx), Some(Mover::HIT));
    click(cx, "hit-highs");
    let highs = Mover::Hit {
        part: HitPart::Highs,
        amount: 40.0,
    };
    assert_eq!(mover(cx), Some(highs));
    // Sound is off, and one click away.
    click(cx, "mover-listen");
    assert!(cx.update(|cx| store.read(cx).state.audio.enabled));

    // The slider of the strip is its last part. Dragged to the right end, it is at its most.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let strip = window.find("mover-strip").bounds();
        assert!(strip.right() <= px(SIDEBAR_WIDTH_PX));
        let y = strip.bottom() - px(19.0);
        window.drag(
            point(strip.left() + px(30.0), y),
            point(strip.right() - px(2.0), y),
            cx,
        );
    })
    .unwrap();
    let most = Mover::Hit {
        part: HitPart::Highs,
        amount: 100.0,
    };
    assert_eq!(mover(cx), Some(most));

    click(cx, "mover-spin");
    assert_eq!(mover(cx), Some(Mover::SPIN));
    click(cx, "hdr-undo");
    assert_eq!(mover(cx), Some(most));
    click(cx, "mover-off");
    assert_eq!(mover(cx), None);
    assert_eq!(value(cx), chosen);
}

#[gpui_kit::test]
fn grabbing_a_spinning_ring_stops_it_where_it_is(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);
    let mut state = create_starter_state();
    state.canvas.aspect = "free".to_string();
    state.transforms.scale = 1.0;
    state.transforms.rotation = 0.0;
    state.movers.set("transforms.rotation", Some(Mover::SPIN));
    let undo = state.history.undo_len();
    let store = cx.new(|_| {
        let mut store = AppStoreEntity::new(state);
        // A quarter turn so far, so the dot is at the bottom.
        let turn = std::f64::consts::FRAC_PI_2;
        store.moving.insert("transforms.rotation".to_string(), turn);
        store
    });
    let for_stage = store.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let stage = cx.new(|cx| PictureStage {
            focus: cx.focus_handle(),
            handles: cx.new(|cx| PictureHandlesOverlay::new(for_stage, cx)),
        });
        Root::new(stage, window, cx)
    });
    let radius = 600.0 * (0.12 + 0.3 * 10f32.ln() / 50f32.ln());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let dot = point(px(400.0), px(300.0 + radius));
        window.drag(dot, dot, cx);
    })
    .unwrap();
    cx.update(|cx| {
        let s = &store.read(cx).state;
        assert_eq!(s.movers.get("transforms.rotation"), None);
        assert!((s.transforms.rotation - std::f64::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(s.history.undo_len(), undo + 1);
    });
}

#[gpui_kit::test]
fn the_handles_on_the_picture_shape_it(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);
    let mut state = create_starter_state();
    state.canvas.aspect = "free".to_string();
    state.generator.generator_type = GeneratorType::Plasma;
    state.transforms.scale = 1.0;
    state.transforms.rotation = 0.0;
    let store = cx.new(|_| AppStoreEntity::new(state));
    let for_stage = store.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let stage = cx.new(|cx| PictureStage {
            focus: cx.focus_handle(),
            handles: cx.new(|cx| PictureHandlesOverlay::new(for_stage, cx)),
        });
        Root::new(stage, window, cx)
    });
    let look = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let s = &store.read(cx).state;
            let t = &s.transforms;
            (t.scale, t.rotation, s.history.undo_len())
        })
    };
    let (_, _, undo_before) = look(cx);

    // The ring at zoom 1: 12% of the picture height, and 30% more for the whole range.
    let radius = |zoom: f64| (600.0 * (0.12 + 0.3 * (zoom / 0.1).ln() / 50f64.ln())) as f32;
    let start = point(px(400.0 + radius(1.0)), px(300.0));

    // Down and out is a quarter turn clockwise and closer. The whole drag is one undo step.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.drag(start, point(px(400.0), px(300.0 + radius(2.0))), cx);
    })
    .unwrap();
    let (zoom, turn, undo) = look(cx);
    assert!((zoom - 2.0).abs() < 0.02, "zoom {zoom}");
    assert!(
        (turn - std::f64::consts::FRAC_PI_2).abs() < 0.02,
        "turn {turn}"
    );
    assert_eq!(undo, undo_before + 1);

    // The drag left the ring focused, so the arrow keys move it.
    cx.update_window(handle.into(), |_, window, cx| {
        window.press("up", cx);
        window.press("left", cx);
    })
    .unwrap();
    let (key_zoom, key_turn, _) = look(cx);
    assert!((key_zoom - zoom - 0.05).abs() < 1e-6, "zoom {key_zoom}");
    assert!((key_turn - turn + 0.05).abs() < 1e-6, "turn {key_turn}");

    // The line can be grabbed away from the dot. The rest of the picture can not.
    cx.update_window(handle.into(), |_, window, cx| {
        let top = 300.0 - radius(key_zoom);
        window.drag(
            point(px(400.0), px(top)),
            point(px(400.0), px(300.0 - radius(1.0))),
            cx,
        );
    })
    .unwrap();
    let (zoom, turn, undo) = look(cx);
    assert!((zoom - 1.0).abs() < 0.02, "zoom {zoom}");
    assert!((turn - key_turn).abs() < 0.02, "turn {turn}");
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(point(px(400.0), px(350.0)), point(px(500.0), px(350.0)), cx);
        window.click("picture-handles-toggle", cx);
        window.drag(start, point(px(400.0), px(500.0)), cx);
    })
    .unwrap();
    assert_eq!(look(cx), (zoom, turn, undo));
    cx.update(|cx| assert!(!store.read(cx).state.ui.show_handles));

    // One slice of six reaches up to 60 degrees. Dragged to 90 degrees, four are left, and the
    // mirror that was off comes on.
    let edge = 600.0 * 0.46;
    let on_edge = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        point(px(400.0 + edge * cos), px(300.0 - edge * sin))
    };
    cx.update_window(handle.into(), |_, window, cx| {
        store.update(cx, |s, cx| {
            s.state.ui.show_handles = true;
            s.state.transforms.rotation = std::f64::consts::FRAC_PI_2;
            s.state.symmetry.enabled = false;
            s.state.symmetry.slices = 6;
            cx.notify();
        });
        window.render_frame(cx);
        window.drag(on_edge(60.0), on_edge(90.0), cx);
    })
    .unwrap();
    let mirror = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let s = &store.read(cx).state;
            (s.symmetry.enabled, s.symmetry.slices, s.history.undo_len())
        })
    };
    assert_eq!(mirror(cx), (true, 4, undo + 1));
    cx.update_window(handle.into(), |_, window, cx| window.press("right", cx))
        .unwrap();
    assert_eq!(mirror(cx).1, 5);

    // The picture is a quarter turn clockwise, so to the right on the screen is its negative y.
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(point(px(400.0), px(300.0)), point(px(445.0), px(300.0)), cx);
    })
    .unwrap();
    let place = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let t = &store.read(cx).state.transforms;
            (t.x.round(), t.y.round())
        })
    };
    assert_eq!(place(cx), (0.0, -50.0));
    cx.update_window(handle.into(), |_, window, cx| window.press("right", cx))
        .unwrap();
    assert_eq!(place(cx), (0.0, -52.0));

    // Mapping shapes hides everything, also the button.
    cx.update_window(handle.into(), |_, window, cx| {
        assert!(window.try_find("picture-handles-toggle").is_some());
        store.update(cx, |s, cx| {
            s.state.projection.editing_surfaces = true;
            cx.notify();
        });
        window.render_frame(cx);
        assert!(window.try_find("picture-handles-toggle").is_none());
    })
    .unwrap();
}

/// Two upright faders, wired up as in a panel. The second goes below 0.
struct Faders {
    store: Entity<AppStoreEntity>,
    sliders: SliderBank,
}

impl Render for Faders {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fader = |section, param| {
            div().w(px(44.0)).child(render_param_fader(
                &self.store,
                &self.sliders,
                section,
                param,
                cx,
            ))
        };
        div()
            .flex()
            .gap(px(6.0))
            .child(fader("generator", "param1"))
            .child(fader("transforms", "x"))
    }
}

#[gpui_kit::test]
fn a_fader_drags_resets_undoes_helps_and_learns(cx: &mut TestAppContext) {
    const ID: &str = "param-generator.param1";
    cx.update(init_lumen_ui);
    let store = cx.new(|_| AppStoreEntity::new(create_starter_state()));
    let for_window = store.clone();
    let handle = cx.open_window(size(px(400.0), px(400.0)), |window, cx| {
        let faders = cx.new(|cx| {
            cx.observe(&for_window, |this: &mut Faders, store, cx| {
                let state = store.read(cx).state.clone();
                this.sliders.sync_from_state(&state, None, cx);
                cx.notify();
            })
            .detach();
            let sliders = SliderBank::new(&for_window, cx);
            Faders {
                store: for_window,
                sliders,
            }
        });
        Root::new(faders, window, cx)
    });
    let value = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.generator.param1);
    // The value is above the well and takes 18 px and a gap of 2.
    let well = cx
        .update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let fader = window.find(ID).bounds();
            assert!(window.try_find("param-transforms.x").is_some());
            point(fader.center().x, fader.top() + px(20.0))
        })
        .unwrap();
    let at = |part: f32| point(well.x, well.y + px(166.0 * (1.0 - part)));

    // Up is more, and one drag is one step to undo.
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(at(0.1), at(0.8), cx);
    })
    .unwrap();
    assert!((value(cx) - 80.0).abs() <= 1.0, "{}", value(cx));
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(at(0.5), at(1.5), cx);
    })
    .unwrap();
    assert_eq!(value(cx), 100.0);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            assert!(s.state.undo());
            cx.notify();
        });
    });
    assert!((value(cx) - 80.0).abs() <= 1.0, "{}", value(cx));

    // Shift moves it a fifth of the way.
    cx.update_window(handle.into(), |_, window, cx| {
        let shift = Modifiers::shift();
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: at(0.2),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at(0.7),
                pressed_button: Some(MouseButton::Left),
                modifiers: shift,
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: at(0.7),
                button: MouseButton::Left,
                modifiers: shift,
                click_count: 1,
            }),
            cx,
        );
    })
    .unwrap();
    assert!((value(cx) - 30.0).abs() <= 1.0, "{}", value(cx));

    // Apart, as a press only takes effect once its window update is over.
    for click_count in [1, 2] {
        cx.update_window(handle.into(), |_, window, cx| {
            let press = MouseDownEvent {
                position: at(0.3),
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseDown(press), cx);
            let release = MouseUpEvent {
                position: at(0.3),
                button: MouseButton::Left,
                click_count,
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::MouseUp(release), cx);
        })
        .unwrap();
    }
    let default = AppState::default_numeric_param("generator", "param1");
    assert_eq!(Some(value(cx)), default);

    cx.update_window(handle.into(), |_, window, cx| window.hover(ID, cx))
        .unwrap();
    let help = cx.update(|cx| store.read(cx).hover_help_key.clone());
    assert_eq!(help.as_deref(), Some("generator.param1"));

    // A click picks it for MIDI learn, a right-click takes the link away.
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.state.set_midi_learn(true);
            s.state.set_midi_mapping("1-cc-20", "generator.param1");
            cx.notify();
        });
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(ID, cx);
    })
    .unwrap();
    let picked = cx.update(|cx| store.read(cx).state.ui.midi_learn_id.clone());
    assert_eq!(picked.as_deref(), Some("generator.param1"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.right_click(ID, cx);
    })
    .unwrap();
    let linked = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let links = &store.read(cx).state.midi.mappings;
            links.values().any(|path| path == "generator.param1")
        })
    };
    assert!(!linked(cx));
}
