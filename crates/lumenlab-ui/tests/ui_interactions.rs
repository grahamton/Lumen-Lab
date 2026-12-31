//! Clicks, drags and key presses on the panels, the faders and the handles, without a screen.

use std::time::{Duration, Instant};

use gpui_kit::base::Root;
use gpui_kit::component::button::Button;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, ElementId, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, PlatformInput, Render, Styled as _, TestAppContext,
    TestSupportExt as _, Window, div, point, px, size,
};
use lumenlab_core::{
    AppState, AudioSource, GeneratorType, HitPart, Mover, PanelId, Point2D, SurfaceEditMode,
    SymmetryType, TilingType, WarpType, create_starter_state,
};
use lumenlab_ui::{
    AppStoreEntity, CONTEXT_WORKSPACE, CONTEXT_WORKSPACE_EDITING, NextCorner, PanelsShell,
    PictureHandlesOverlay, ProjectionCalibrationOverlay, ProjectionSurfaceEditorOverlay, Redo,
    SelectCorner1, SliderBank, ToggleFreeze, ToggleSidebar, Undo, bind_lumen_keys, init_lumen_ui,
    render_param_fader,
};

/// The panels around an empty picture, as in the main window.
struct TestWorkspace {
    panels: Entity<PanelsShell>,
}

impl TestWorkspace {
    fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        let panels = cx.new(|cx| PanelsShell::new(store.clone(), cx));
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        cx.observe(&panels, |_, _, cx| cx.notify()).detach();
        Self { panels }
    }
}

impl Render for TestWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let picture = div().id("picture").test_support().flex_1().h_full();
        let workspace = self
            .panels
            .update(cx, |panels, cx| panels.frame(picture, window, cx));
        div()
            .id("lumen-workspace-root")
            .size_full()
            .key_context(CONTEXT_WORKSPACE)
            .child(workspace)
    }
}

fn open_workspace(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (Entity<AppStoreEntity>, AnyWindowHandle) {
    cx.update(|cx| {
        init_lumen_ui(cx);
        bind_lumen_keys(cx);
    });
    let store = cx.new(|_| AppStoreEntity::new(create_starter_state()));
    let for_window = store.clone();
    let handle = cx.open_window(size(px(width), px(height)), |window, cx| {
        let workspace = cx.new(|cx| TestWorkspace::new(for_window, cx));
        Root::new(workspace, window, cx)
    });
    (store, handle.into())
}

fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
}

/// Where `id` is, or `None` if it is not on screen.
fn place(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    id: impl Into<ElementId>,
) -> Option<Bounds<Pixels>> {
    let id = id.into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).map(|found| found.bounds())
    })
    .unwrap()
}

#[gpui_kit::test]
fn every_panel_closes_and_comes_back_with_the_mouse(cx: &mut TestAppContext) {
    for (width, height) in [(1440.0, 900.0), (900.0, 640.0)] {
        let (store, window) = open_workspace(cx, width, height);
        let is_open = |cx: &mut TestAppContext, id: PanelId| {
            cx.update(|cx| store.read(cx).state.ui.open_panels.has(id))
        };
        click(cx, window, "top-output-btn");
        let picture = place(cx, window, "picture").unwrap();
        assert!(
            picture.size.width > px(250.0) && picture.size.height > px(150.0),
            "{picture:?}"
        );
        let look = cx.update(|cx| {
            serde_json::to_value(store.read(cx).state.effective_authored_scene_state()).unwrap()
        });
        for id in PanelId::all() {
            let name = id.name();
            // From the menu first, as a narrow window may have to scroll to the panel.
            assert!(is_open(cx, id), "{name}");
            for expected in [false, true] {
                click(cx, window, "top-panels-btn");
                click(cx, window, ElementId::Name(format!("menu-{name}").into()));
                assert_eq!(is_open(cx, id), expected, "{name} from the menu");
                cx.update(|cx| {
                    store.update(cx, |s, cx| {
                        s.panels_menu = false;
                        cx.notify();
                    })
                });
            }
            let close = ElementId::Name(format!("close-{name}").into());
            let at = place(cx, window, close.clone()).unwrap();
            if at.right() <= px(width) && at.bottom() <= px(height) {
                click(cx, window, close);
                assert!(
                    !is_open(cx, id),
                    "{name} from its header at {width}: {at:?}"
                );
                click(cx, window, "panel-bring-back");
                assert!(is_open(cx, id), "{name} brought back");
            } else {
                assert!(width < 1000.0, "{name} is cut off at {at:?}");
            }
        }
        assert_eq!(place(cx, window, "picture"), Some(picture));
        cx.update(|cx| {
            let state = &store.read(cx).state;
            let now = serde_json::to_value(state.effective_authored_scene_state()).unwrap();
            assert_eq!(now, look, "closing a panel must not change the picture");
        });

        // The picture takes the room, and the show controls stay.
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                PanelId::all().for_each(|id| s.set_panel(id, false));
                cx.notify();
            })
        });
        let alone = place(cx, window, "picture").unwrap();
        assert!(alone.size.width > px(width - 20.0) && alone.size.height > px(height - 90.0));
        for id in [
            "top-freeze-btn",
            "top-rec-btn",
            "top-blackout-btn",
            "hdr-undo",
            "hdr-redo",
            "hdr-handles",
            "top-mcp-btn",
        ] {
            let at = place(cx, window, id).unwrap();
            assert!(
                at.left() > px(0.0) && at.right() <= px(width),
                "{id} {at:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn every_panel_closes_and_comes_back_with_the_keyboard(cx: &mut TestAppContext) {
    let (store, window) = open_workspace(cx, 900.0, 640.0);
    let press = |cx: &mut TestAppContext, key: &str| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.press(key, cx);
        })
        .unwrap();
    };
    let open = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let panels = &store.read(cx).state.ui.open_panels;
            PanelId::all()
                .filter(|id| panels.has(*id))
                .collect::<Vec<_>>()
        })
    };
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            PanelId::all().for_each(|id| s.set_panel(id, false));
            s.panels_menu = true;
            cx.notify();
        })
    });
    place(cx, window, "panels-menu").unwrap();
    assert!(open(cx).is_empty());

    // The panels come after the last of the three layouts.
    for _ in 0..2 {
        press(cx, "down");
    }
    for id in PanelId::all() {
        press(cx, "down");
        press(cx, "space");
        assert_eq!(open(cx), [id]);
        press(cx, "enter");
        assert!(open(cx).is_empty());
    }
    press(cx, "down");
    press(cx, "enter");
    assert_eq!(open(cx).len(), 11, "after the last one comes Everything");
    press(cx, "escape");
    assert_eq!(place(cx, window, "panels-menu"), None);
}

#[gpui_kit::test]
fn the_top_bar_has_the_handles_and_the_mcp_server(cx: &mut TestAppContext) {
    // The smallest window there is.
    let (store, window) = open_workspace(cx, 900.0, 640.0);
    let handles = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.ui.show_handles);
    assert!(handles(cx));
    click(cx, window, "hdr-handles");
    assert!(!handles(cx));
    click(cx, window, "hdr-handles");
    assert!(handles(cx));

    let server = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let s = store.read(cx);
            (s.state.ui.assistant_enabled, s.share_look, s.share_pictures)
        })
    };
    assert_eq!(place(cx, window, "mcp-panel"), None);
    click(cx, window, "top-mcp-btn");
    click(cx, window, "mcp-enable");
    assert_eq!(server(cx), (true, false, false), "no pictures by itself");
    let panel = place(cx, window, "mcp-panel").unwrap();
    assert!(
        panel.left() >= px(0.0) && panel.right() <= px(900.0) && panel.bottom() <= px(640.0),
        "{panel:?}"
    );
    click(cx, window, "mcp-share-output");
    assert_eq!(server(cx), (true, true, false), "two permissions");
    click(cx, window, "mcp-share-room");
    assert_eq!(server(cx), (true, true, true));
    click(cx, window, "mcp-enable");
    click(cx, window, "mcp-enable");
    assert_eq!(server(cx), (true, false, false), "off takes them back");

    // A click beside the panel closes it and does nothing else.
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        let beside = point(px(20.0), px(400.0));
        window.drag(beside, beside, cx);
    })
    .unwrap();
    assert_eq!(place(cx, window, "mcp-panel"), None);
    assert_eq!(server(cx), (true, false, false));
}

#[gpui_kit::test]
fn mirror_swaps_one_fader_in_a_narrow_window(cx: &mut TestAppContext) {
    let (_store, window) = open_workspace(cx, 900.0, 640.0);
    for (button, shown, hidden) in [
        ("mirror-on", "slices", "offset"),
        ("mirror-side", "offset", "slices"),
        ("mirror-top", "offset", "slices"),
        ("mirror-on", "slices", "offset"),
    ] {
        click(cx, window, button);
        let fader = |param| ElementId::Name(format!("param-symmetry.{param}").into());
        assert!(place(cx, window, fader(hidden)).is_none(), "{button}");
        let at = place(cx, window, fader(shown)).unwrap();
        let panel = place(cx, window, "panel-Mirror").unwrap();
        assert!(
            at.left() >= panel.left() && at.right() <= panel.right(),
            "{button} {at:?}"
        );
        assert!(at.right() <= px(900.0) && at.bottom() <= px(640.0));
    }
}

#[gpui_kit::test]
fn the_controls_in_the_panels_work(cx: &mut TestAppContext) {
    let (store, window) = open_workspace(cx, 1440.0, 900.0);
    for (id, expected) in [
        ("gen-vor", GeneratorType::Voronoi),
        ("gen-grid", GeneratorType::Grid),
        ("gen-liq", GeneratorType::Liquid),
        ("gen-pla", GeneratorType::Plasma),
        ("gen-fra", GeneratorType::Fractal),
        ("gen-lig", GeneratorType::LightShow),
        ("gen-fer", GeneratorType::Ferrofluid),
        ("gen-ink", GeneratorType::FerroInk),
        ("gen-fil", GeneratorType::Filament),
        ("gen-ice", GeneratorType::IceDye),
        ("gen-bark", GeneratorType::Bark),
        ("gen-poi", GeneratorType::Poi),
        ("gen-whip", GeneratorType::Whip),
        // Last, as Texture is only here.
        ("gen-gat", GeneratorType::Gates),
    ] {
        click(cx, window, id);
        let now = cx.update(|cx| store.read(cx).state.generator.generator_type);
        assert_eq!(now, expected);
    }

    macro_rules! now {
        ($s:ident => $value:expr) => {
            cx.update(|cx| {
                let $s = &store.read(cx).state;
                $value
            })
        };
    }
    click(cx, window, "mirror-on");
    assert!(now!(s => s.symmetry.enabled));
    click(cx, window, "mirror-side");
    assert_eq!(now!(s => s.symmetry.symmetry_type), SymmetryType::MirrorX);
    click(cx, window, "mirror-off");
    assert!(!now!(s => s.symmetry.enabled));
    click(cx, window, "warp-log");
    assert_eq!(now!(s => s.warp.warp_type), WarpType::LogPolar);
    click(cx, window, "tile-p4m");
    assert_eq!(now!(s => s.tiling.tiling_type), TilingType::P4m);
    assert!(
        now!(s => s.tiling.scale) > 1.0,
        "one copy would look the same"
    );
    let flipped = now!(s => s.effects.invert);
    click(cx, window, "color-invert-btn");
    assert_ne!(now!(s => s.effects.invert), flipped);
    let round = now!(s => s.canvas.shape);
    click(cx, window, "fx-round-btn");
    assert_ne!(now!(s => s.canvas.shape), round);
    click(cx, window, "motion-still");
    assert!(!now!(s => s.movers.drifts()));
    click(cx, window, "motion-drift-btn");
    assert!(now!(s => s.movers.drifts()));
    for id in PanelId::CONSOLE {
        click(
            cx,
            window,
            ElementId::Name(format!("reset-{}", id.name()).into()),
        );
        assert!(!now!(s => id.in_use(s)), "{id:?}");
    }
    place(cx, window, "music-status").unwrap();
    place(cx, window, "music-moves").unwrap();
    click(cx, window, "as-system");
    assert!(now!(s => s.audio.enabled && s.audio.source == AudioSource::System));
    click(cx, window, "as-off");
    assert!(!now!(s => s.audio.enabled));

    // A look is only deleted by the second click, and Undo brings it back.
    click(cx, window, "preset-save-look-btn");
    let look = format!("look-del-{}", now!(s => s.snapshots[0].id.clone()));
    assert!(place(cx, window, ElementId::Name(look.clone().into())).is_none());
    click(cx, window, "looks-edit-btn");
    click(cx, window, ElementId::Name(look.clone().into()));
    assert_eq!(now!(s => s.snapshots.len()), 1);
    click(cx, window, ElementId::Name(look.into()));
    assert!(now!(s => s.snapshots.is_empty()));
    click(cx, window, "hdr-undo");
    assert_eq!(now!(s => s.snapshots.len()), 1);
    click(cx, window, "hdr-redo");
    assert!(now!(s => s.snapshots.is_empty()));

    // Every fader that a panel promises is there, and inside the window.
    let last = now!(s => s.generator.generator_type);
    for (id, pattern) in [GeneratorType::Ferrofluid, last]
        .into_iter()
        .flat_map(|pattern| PanelId::all().map(move |id| (id, pattern)))
    {
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                s.state.generator.generator_type = pattern;
                cx.notify();
            });
        });
        let scene = cx.update(|cx| store.read(cx).state.effective_authored_scene_state());
        for (section, param) in id.params_for_scene(&scene) {
            let name = format!("param-{section}.{param}");
            let at = place(cx, window, ElementId::Name(name.clone().into())).unwrap();
            // With the faders of Ferrofluid the row is wider and scrolls, but Pattern comes first.
            let scrolls = pattern == GeneratorType::Ferrofluid && id != PanelId::Pattern;
            assert!(
                at.left() > px(0.0)
                    && (scrolls || at.right() <= px(1440.0))
                    && at.bottom() < px(900.0),
                "{name} {at:?}"
            );
        }
    }

    let before = now!(s => (s.generator.generator_type, s.history.undo_len()));
    click(cx, window, "source-surprise-btn");
    assert!(now!(s => s.history.undo_len()) > before.1);
    click(cx, window, "hdr-undo");
    assert_eq!(now!(s => s.generator.generator_type), before.0);
    click(cx, window, "hdr-redo");
    assert!(!now!(s => s.history.can_redo()));

    let frozen = now!(s => s.ui.global_pause);
    click(cx, window, "top-freeze-btn");
    assert_ne!(now!(s => s.ui.global_pause), frozen);
    click(cx, window, "top-blackout-btn");
    assert!(now!(s => s.projection.blackout));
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
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, _| this.hits.push("panels")))
            .on_action(cx.listener(|this, _: &NextCorner, _, _| this.hits.push("next")))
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
            vec!["click", "freeze", "undo", "redo", "redo", "panels"],
        ),
        (
            CONTEXT_WORKSPACE_EDITING,
            vec!["click", "freeze", "undo", "redo", "redo", "corner", "next"],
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
            for key in ["space", "MOD-z", "MOD-shift-z", "MOD-y", "1", "tab"] {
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
    let (store, handle) = open_workspace(cx, 1440.0, 900.0);
    let click = |cx: &mut TestAppContext, id: &'static str| click(cx, handle, id);
    let mover = |cx: &mut TestAppContext| {
        cx.update(|cx| store.read(cx).state.movers.get("generator.param2"))
    };
    let value = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.generator.param2);

    let chosen = value(cx);
    assert_eq!(mover(cx), None);
    click(cx, "move-generator.param2");
    assert_eq!(mover(cx), None);
    click(cx, "hit-kick");
    assert_eq!(mover(cx), Some(Mover::HIT));
    click(cx, "hit-highs");
    let highs = Mover::Hit {
        part: HitPart::Highs,
        amount: 20.0,
    };
    assert_eq!(mover(cx), Some(highs));
    // Sound is off, and one click away.
    click(cx, "mover-listen");
    assert!(cx.update(|cx| store.read(cx).state.audio.enabled));

    // The slider of the strip is its last part. Dragged to the right end, it is at its most.
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let strip = window.find("mover-strip").bounds();
        // Over the picture, just above the row of faders.
        let row = window.find("panels-console").bounds();
        assert!(strip.top() > px(0.0) && strip.bottom() <= row.top());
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
    // Reset keeps what moves it and takes how much back.
    click(cx, "hit-bass");
    click(cx, "mover-reset");
    let fresh = Mover::Hit {
        part: HitPart::Bass,
        amount: 20.0,
    };
    assert_eq!(mover(cx), Some(fresh));
    click(cx, "mover-off");
    assert_eq!(mover(cx), None);
    assert_eq!(value(cx), chosen);

    // The strip closes with its button, and with a click beside it that does nothing else.
    let shown = |cx: &mut TestAppContext| place(cx, handle, "mover-strip").is_some();
    click(cx, "mover-close");
    assert!(!shown(cx));
    assert_eq!(place(cx, handle, "mover-backdrop"), None);
    click(cx, "move-generator.param2");
    assert!(shown(cx));
    let beside = place(cx, handle, "param-generator.param1").unwrap();
    let param1 = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.generator.param1);
    let before = param1(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let top = point(beside.center().x, beside.top() + px(30.0));
        window.drag(top, top, cx);
    })
    .unwrap();
    assert!(!shown(cx));
    assert_eq!(param1(cx), before, "the click that closes it moved a fader");

    // Blackout stays in reach while it is open.
    click(cx, "move-generator.param2");
    click(cx, "top-blackout-btn");
    assert!(cx.update(|cx| store.read(cx).state.projection.blackout));
    assert!(shown(cx));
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
        store.update(cx, |s, cx| {
            s.state.ui.show_handles = false;
            cx.notify();
        });
        window.render_frame(cx);
        window.drag(start, point(px(400.0), px(500.0)), cx);
    })
    .unwrap();
    assert_eq!(look(cx), (zoom, turn, undo));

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

    // Mapping shapes puts the handles away: the same drag moves nothing.
    cx.update_window(handle.into(), |_, window, cx| {
        store.update(cx, |s, cx| {
            s.state.projection.editing_surfaces = true;
            cx.notify();
        });
        window.render_frame(cx);
        window.drag(point(px(400.0), px(300.0)), point(px(445.0), px(300.0)), cx);
    })
    .unwrap();
    assert_eq!(place(cx), (0.0, -52.0));
}

#[gpui_kit::test]
fn holding_the_picture_is_a_magnet_unless_a_handle_is_there(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);
    let mut state = create_starter_state();
    state.canvas.aspect = "free".to_string();
    state.generator.generator_type = GeneratorType::Ferrofluid;
    let look = state.effective_authored_scene_state();
    let undo = state.history.undo_len();
    let store = cx.new(|_| AppStoreEntity::new(state));
    let for_stage = store.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let stage = cx.new(|cx| PictureStage {
            focus: cx.focus_handle(),
            handles: cx.new(|cx| PictureHandlesOverlay::new(for_stage, cx)),
        });
        Root::new(stage, window, cx)
    });
    let event = |cx: &mut TestAppContext, kind: &str, x: f32, y: f32| {
        let position = point(px(x), px(y));
        let event = match kind {
            "down" => PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            "drag" => PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            _ => PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
        };
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_event(event, cx);
        })
        .unwrap();
        cx.update(|cx| store.read(cx).magnet)
    };
    let show = |cx: &mut TestAppContext, change: &dyn Fn(&mut AppState)| {
        cx.update(|cx| {
            store.update(cx, |s, cx| {
                change(&mut s.state);
                cx.notify();
            });
        });
    };

    for shown in [true, false] {
        show(cx, &|state| state.ui.show_handles = shown);
        assert_eq!(event(cx, "down", 80.0, 60.0), Some([0.1, 0.1]));
        assert_eq!(event(cx, "drag", 400.0, 450.0), Some([0.5, 0.75]));
        assert_eq!(event(cx, "up", 400.0, 450.0), None);
    }
    // It changes no setting and nothing to undo.
    cx.update(|cx| {
        let state = &store.read(cx).state;
        assert_eq!(state.effective_authored_scene_state(), look);
        assert_eq!(state.history.undo_len(), undo);
    });

    // The cross in the middle is a handle, but only while it is shown.
    assert_eq!(event(cx, "down", 400.0, 300.0), Some([0.5, 0.5]));
    event(cx, "up", 400.0, 300.0);
    show(cx, &|state| state.ui.show_handles = true);
    assert_eq!(event(cx, "down", 400.0, 300.0), None);
    assert_eq!(event(cx, "drag", 80.0, 60.0), None);
    event(cx, "up", 80.0, 60.0);

    // Not while editing shapes or lining up, also when that starts during a pull.
    event(cx, "down", 80.0, 60.0);
    show(cx, &|state| state.projection.editing_surfaces = true);
    assert_eq!(event(cx, "drag", 90.0, 60.0), None);
    event(cx, "up", 90.0, 60.0);
    assert_eq!(event(cx, "down", 80.0, 60.0), None);
    event(cx, "up", 80.0, 60.0);
    show(cx, &|state| {
        state.projection.editing_surfaces = false;
        state.projection.calibrating = true;
    });
    assert_eq!(event(cx, "down", 80.0, 60.0), None);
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
    // The middle of the cap travels the 138 px of the well, less half a cap at both ends.
    let at = |part: f32| point(well.x, well.y + px(5.5 + 127.0 * (1.0 - part)));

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

    // Taking hold of the cap off its middle does not move it, and it then follows the pointer.
    let held = value(cx);
    let on_cap = point(at(0.8).x, at(0.8).y + px(4.0));
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(on_cap, on_cap, cx)
    })
    .unwrap();
    assert_eq!(value(cx), held);
    let lower = point(on_cap.x, on_cap.y + px(63.5));
    cx.update_window(handle.into(), |_, window, cx| {
        window.drag(on_cap, lower, cx)
    })
    .unwrap();
    assert!((value(cx) - 30.0).abs() <= 1.0, "{}", value(cx));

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

    // Letting go of Shift mid-drag goes on from the fine value and not from the pointer.
    let event = |cx: &mut TestAppContext, event: PlatformInput| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_event(event, cx);
        })
        .unwrap();
    };
    let to = |part: f32, modifiers: Modifiers| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position: at(part),
            pressed_button: Some(MouseButton::Left),
            modifiers,
        })
    };
    event(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position: at(0.3),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    );
    event(cx, to(0.8, Modifiers::shift()));
    let fine = value(cx);
    assert!((fine - 40.0).abs() <= 1.0, "{fine}");
    event(cx, to(0.8, Modifiers::default()));
    assert_eq!(value(cx), fine, "it jumped to the pointer");
    event(cx, to(0.7, Modifiers::default()));
    assert!((value(cx) - (fine - 10.0)).abs() <= 1.0, "{}", value(cx));
    event(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position: at(0.7),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
    );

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
    // Picking it, also with a click far from the value or a double-click, leaves the value alone.
    let shown = value(cx);
    for click_count in [1, 2] {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    position: at(0.95),
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
            window.dispatch_event(
                PlatformInput::MouseUp(MouseUpEvent {
                    position: at(0.95),
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                }),
                cx,
            );
        })
        .unwrap();
        assert_eq!(value(cx), shown, "MIDI learn moved it");
    }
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

#[gpui_kit::test]
fn the_faders_make_room_for_lining_up_in_a_low_window(cx: &mut TestAppContext) {
    for (width, height, stays) in [(1440.0, 900.0, true), (900.0, 640.0, false)] {
        let (store, window) = open_workspace(cx, width, height);
        let line_up = |cx: &mut TestAppContext, on: bool| {
            cx.update(|cx| {
                store.update(cx, |s, cx| {
                    s.state.projection.calibrating = on;
                    cx.notify();
                });
            });
        };
        line_up(cx, true);
        assert_eq!(place(cx, window, "panels-console").is_some(), stays);
        line_up(cx, false);
        assert!(place(cx, window, "panels-console").is_some());
    }
}

/// The handles for lining up and for shapes, as on the picture.
struct MappingStage {
    line_up: Entity<ProjectionCalibrationOverlay>,
    shapes: Entity<ProjectionSurfaceEditorOverlay>,
}

impl Render for MappingStage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .relative()
            .child(self.line_up.clone())
            .child(self.shapes.clone())
    }
}

#[gpui_kit::test]
fn one_drag_of_a_shape_or_line_up_corner_is_one_undo_step(cx: &mut TestAppContext) {
    cx.update(init_lumen_ui);
    let mut state = create_starter_state();
    state.canvas.aspect = "free".to_string();
    let id = state.add_projection_surface(None);
    let quad = [(0.25, 0.25), (0.75, 0.25), (0.75, 0.75), (0.25, 0.75)];
    let quad = quad.map(|(x, y)| Point2D::new(x, y));
    state.set_projection_surface_points(&id, quad);
    state.history.clear();
    let store = cx.new(|_| AppStoreEntity::new(state));
    let for_stage = store.clone();
    let handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
        let stage = cx.new(|cx| MappingStage {
            line_up: cx.new(|cx| ProjectionCalibrationOverlay::new(for_stage.clone(), cx)),
            shapes: cx.new(|cx| ProjectionSurfaceEditorOverlay::new(for_stage, cx)),
        });
        Root::new(stage, window, cx)
    });
    // Down at the first point and up at the last one, with every point on the way.
    let drag = |cx: &mut TestAppContext, path: &[(f32, f32)]| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let at = |i: usize| point(px(path[i].0), px(path[i].1));
            let down = MouseDownEvent {
                button: MouseButton::Left,
                position: at(0),
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            for i in 1..path.len() {
                let to = MouseMoveEvent {
                    position: at(i),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Modifiers::default(),
                };
                window.dispatch_event(PlatformInput::MouseMove(to), cx);
                window.render_frame(cx);
            }
            let up = MouseUpEvent {
                button: MouseButton::Left,
                position: at(path.len() - 1),
                modifiers: Modifiers::default(),
                click_count: 1,
            };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
            window.render_frame(cx);
        })
        .unwrap();
    };
    macro_rules! with {
        ($s:ident => $e:expr) => {
            cx.update(|cx| {
                store.update(cx, |$s, cx| {
                    let result = $e;
                    cx.notify();
                    result
                })
            })
        };
    }

    // A click on a handle is no step.
    drag(cx, &[(200.0, 150.0)]);
    assert!(!with!(s => s.can_undo()));

    let path = [(200.0, 150.0), (180.0, 140.0), (150.0, 120.0), (80.0, 60.0)];
    drag(cx, &path);
    let moved = with!(s => s.state.projection.surfaces[0].points);
    assert!((moved[0].x - 0.1).abs() < 0.01 && (moved[0].y - 0.1).abs() < 0.01);
    assert_eq!(with!(s => s.state.history.undo_len()), 1);
    assert!(with!(s => s.undo()));
    assert_eq!(with!(s => s.state.projection.surfaces[0].points), quad);
    assert!(with!(s => s.redo()));
    assert_eq!(with!(s => s.state.projection.surfaces[0].points), moved);
    assert!(with!(s => s.undo()));

    // A cut point.
    with!(s => s.state.projection.surface_edit_mode = SurfaceEditMode::Mask);
    let cut = with!(s => s.state.projection.surfaces[0].mask_points.clone());
    drag(cx, &[(200.0, 150.0), (240.0, 180.0), (280.0, 210.0)]);
    assert_ne!(
        with!(s => s.state.projection.surfaces[0].mask_points.clone()),
        cut
    );
    assert_eq!(with!(s => s.state.history.undo_len()), 1);
    assert!(with!(s => s.undo()));
    assert_eq!(
        with!(s => s.state.projection.surfaces[0].mask_points.clone()),
        cut
    );

    // A line up corner.
    with!(s => {
        s.state.projection.editing_surfaces = false;
        s.state.set_projection_calibrating(true);
    });
    drag(
        cx,
        &[(20.0, 20.0), (30.0, 30.0), (60.0, 60.0), (80.0, 60.0)],
    );
    let corners = with!(s => s.state.projection.corners).unwrap();
    assert!((corners[0].x - 0.1).abs() < 0.01 && (corners[0].y - 0.1).abs() < 0.01);
    assert_eq!(with!(s => s.state.history.undo_len()), 1);
    assert!(with!(s => s.undo()));
    assert_eq!(with!(s => s.state.projection.corners), None);
    assert!(with!(s => s.redo()));
    assert_eq!(with!(s => s.state.projection.corners), Some(corners));
}

/// The upright and the flat fader both drag to the end and double-click back.
#[gpui_kit::test]
fn faders_drag_and_double_click_back(cx: &mut TestAppContext) {
    let (store, window) = open_workspace(cx, 1440.0, 900.0);
    for (id, section, param) in [
        ("param-effects.bloom", "effects", "bloom"),
        ("param-audio.sensitivity", "audio", "sensitivity"),
        ("param-audio.bass", "audio", "bass"),
        ("param-audio.high", "audio", "high"),
    ] {
        let row = place(cx, window, id).unwrap();
        let value = |cx: &mut TestAppContext| {
            cx.update(|cx| {
                let state = &store.read(cx).state;
                state.get_numeric_param(section, param).unwrap()
            })
        };
        // Upright faders go up, flat ones to the right. Both start in the middle of the track.
        let upright = row.size.height > row.size.width;
        // The fader of a flat row is below its name.
        let middle = if upright {
            row.center()
        } else {
            point(row.center().x, row.bottom() - px(11.0))
        };
        let far = if upright {
            point(middle.x, middle.y - px(400.0))
        } else {
            point(middle.x + px(600.0), middle.y)
        };
        let before = value(cx);
        cx.update_window(window, |_, window, cx| window.drag(middle, far, cx))
            .unwrap();
        let dragged = value(cx);
        let spec = lumenlab_core::get_control_spec(section, param).unwrap();
        assert!(
            (dragged - spec.max).abs() < 1e-6,
            "{id}: {before} to {dragged}"
        );

        // Apart, as a press only takes effect once its window update is over.
        for click_count in [1, 2] {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                let press = MouseDownEvent {
                    position: middle,
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::MouseDown(press), cx);
                let release = MouseUpEvent {
                    position: middle,
                    button: MouseButton::Left,
                    click_count,
                    ..Default::default()
                };
                window.dispatch_event(PlatformInput::MouseUp(release), cx);
            })
            .unwrap();
        }
        let reset = AppState::default_numeric_param(section, param).unwrap();
        assert!((value(cx) - reset).abs() < 1e-6, "{id}: {}", value(cx));
    }
}

/// A workspace with `count` saved looks, all different.
fn open_with_looks(
    cx: &mut TestAppContext,
    count: usize,
    width: f32,
    height: f32,
) -> (Entity<AppStoreEntity>, AnyWindowHandle) {
    let (store, window) = open_workspace(cx, width, height);
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            for i in 0..count {
                s.state.set_color(|c| c.hue = i as f64);
                s.state.add_snapshot();
            }
            // Changes shortly after each other are one step.
            s.state.history = Default::default();
            cx.notify();
        });
    });
    (store, window)
}

#[gpui_kit::test]
fn a_pad_works_on_the_press_and_the_one_that_shows_is_marked(cx: &mut TestAppContext) {
    let (store, window) = open_with_looks(cx, 2, 1440.0, 900.0);
    let state = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.clone());
    let looks = cx.update(|cx| store.read(cx).looks());
    assert!(!state(cx).is_showing(&looks[0].state));
    let undo_steps = state(cx).history.undo_len();
    let at = place(cx, window, ElementId::Name(looks[0].pad.clone().into())).unwrap();
    let press = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button: MouseButton::Left,
                    position: at.center(),
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();
    };
    press(cx);
    let now = state(cx);
    assert!(now.is_showing(&looks[0].state), "before the release");
    assert!(!now.is_showing(&looks[1].state));
    assert_eq!(now.history.undo_len(), undo_steps + 1);
    press(cx);
    assert_eq!(state(cx).history.undo_len(), undo_steps + 1);

    click(cx, window, "hdr-undo");
    assert!(state(cx).is_showing(&looks[1].state));
    click(cx, window, "builtin-preset-3");
    assert!(state(cx).is_showing(&looks[2 + 3].state));
}

#[gpui_kit::test]
fn looks_panel_sets_the_beat_transition_length(cx: &mut TestAppContext) {
    let (store, window) = open_with_looks(cx, 1, 1440.0, 900.0);

    click(cx, window, "looks-transition-8");

    assert_eq!(
        cx.update(|cx| store.read(cx).state.ui.look_transition_length),
        lumenlab_core::LookTransitionLength::EightBeats
    );
}

#[gpui_kit::test]
fn a_look_is_renamed_and_typing_does_not_start_anything(cx: &mut TestAppContext) {
    let (store, window) = open_with_looks(cx, 1, 1440.0, 900.0);
    let state = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.clone());
    let id = state(cx).snapshots[0].id.clone();
    let first = state(cx).snapshots[0].name.clone();
    let rename = ElementId::Name(format!("look-rename-{id}").into());
    assert!(
        place(cx, window, rename.clone()).is_none(),
        "it can not be hit by accident"
    );
    let type_name = |cx: &mut TestAppContext, keys: &[&str]| {
        for key in keys {
            cx.update_window(window, |_, window, cx| {
                window.render_frame(cx);
                window.press(key, cx);
            })
            .unwrap();
        }
    };
    let before = state(cx);
    click(cx, window, "looks-edit-btn");
    click(cx, window, rename.clone());
    type_name(cx, &["s", "h", "b", "f", "space", "l", "1", "enter"]);
    let now = state(cx);
    assert_eq!(now.snapshots.len(), 1, "S saved a look");
    assert_eq!(now.snapshots[0].name, "shbf l1");
    assert_eq!(now.ui, before.ui);
    assert_eq!(now.projection, before.projection);

    click(cx, window, rename.clone());
    type_name(cx, &["x", "escape"]);
    assert_eq!(state(cx).snapshots[0].name, "shbf l1");
    assert!(place(cx, window, rename.clone()).is_some());

    // A click somewhere else keeps the name.
    click(cx, window, rename);
    type_name(cx, &["y"]);
    click(cx, window, "builtin-preset-1");
    assert_eq!(state(cx).snapshots[0].name, "y");
    click(cx, window, "hdr-undo");
    for _ in 0..2 {
        click(cx, window, "hdr-undo");
    }
    assert_eq!(state(cx).snapshots[0].name, first);
}

#[gpui_kit::test]
fn the_pads_fit_with_1_14_and_40_looks_and_in_a_low_window(cx: &mut TestAppContext) {
    for (count, width, height) in [
        (0, 1440.0, 900.0),
        (1, 1440.0, 900.0),
        (14, 1440.0, 900.0),
        (40, 1440.0, 900.0),
        (40, 900.0, 640.0),
    ] {
        let (store, window) = open_with_looks(cx, count, width, height);
        let looks = cx.update(|cx| store.read(cx).looks());
        let others = looks.iter().filter(|look| look.saved.is_none()).count();
        assert_eq!(looks.len(), count + others);
        let body = place(cx, window, "body-Looks").unwrap();
        let pads: Vec<_> = (looks.iter())
            .map(|look| place(cx, window, ElementId::Name(look.pad.clone().into())).unwrap())
            .collect();
        for pad in &pads {
            assert!(pad.left() >= body.left() && pad.right() <= body.right());
            assert!(pad.size.width >= px(130.0) && pad.size.height >= px(110.0));
            assert_eq!(pad.size, pads[0].size);
        }
        // At least the first row can be hit without scrolling.
        assert!(pads[1].bottom() <= body.bottom(), "{count} in {height}");
        for button in ["preset-save-look-btn", "looks-edit-btn", "close-Looks"] {
            let at = place(cx, window, button).unwrap();
            assert!(at.bottom() <= body.top(), "{button} does not scroll away");
            assert!(at.right() <= px(width));
        }
    }
}

#[gpui_kit::test]
fn the_tempo_is_tapped_and_changed_in_the_top_bar(cx: &mut TestAppContext) {
    // The smallest window there is.
    let (store, window) = open_workspace(cx, 900.0, 640.0);
    let tempo = |cx: &mut TestAppContext| cx.update(|cx| store.read(cx).state.tempo.clone());
    let press = |cx: &mut TestAppContext, id: &'static str, button: MouseButton| {
        let at = place(cx, window, id).unwrap().center();
        cx.update_window(window, |_, window, cx| {
            window.dispatch_event(
                PlatformInput::MouseDown(MouseDownEvent {
                    button,
                    position: at,
                    modifiers: Modifiers::default(),
                    click_count: 1,
                    first_mouse: false,
                }),
                cx,
            );
        })
        .unwrap();
    };
    // It counts when the button goes down, and once for each click.
    press(cx, "tempo-tap", MouseButton::Left);
    let light = cx.update(|cx| store.read(cx).beat_light);
    assert_eq!(light, Some(0));

    click(cx, window, "tempo-panel-btn");
    let panel = place(cx, window, "tempo-panel").unwrap();
    assert!(panel.right() <= px(900.0) && panel.bottom() <= px(640.0));
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            let start = Instant::now();
            for i in 0..4 {
                s.state
                    .tempo
                    .tap(start + Duration::from_millis(3000 + i * 500));
            }
            cx.notify();
        })
    });
    assert_eq!(tempo(cx).label(), "120");
    click(cx, window, "tempo-halve");
    assert_eq!(tempo(cx).label(), "60");
    click(cx, window, "tempo-double");
    assert_eq!(tempo(cx).label(), "120");
    for id in ["tempo-earlier", "tempo-later", "tempo-one"] {
        let before = tempo(cx);
        click(cx, window, id);
        assert_ne!(tempo(cx), before, "{id}");
        assert_eq!(tempo(cx).label(), "120", "{id}");
    }
    click(cx, window, "tempo-panel-btn");
    assert_eq!(place(cx, window, "tempo-panel"), None);

    // MIDI Learn waits for a pad and does not tap.
    click(cx, window, "hdr-midi");
    let before = tempo(cx);
    press(cx, "tempo-tap", MouseButton::Left);
    assert_eq!(tempo(cx), before);
    let learns = cx.update(|cx| store.read(cx).state.ui.midi_learn_id.clone());
    assert_eq!(learns.as_deref(), Some("tempo.tap"));
    cx.update(|cx| {
        store.update(cx, |s, cx| {
            s.state.set_midi_mapping("1-noteOn-36", "tempo.tap");
            cx.notify();
        })
    });
    press(cx, "tempo-tap", MouseButton::Right);
    assert!(cx.update(|cx| store.read(cx).state.midi.mappings.is_empty()));
}
