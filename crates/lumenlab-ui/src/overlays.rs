//! Interactive 2D vector projection overlays rendered in `deferred(...)` ON TOP of the
//! zero-copy `wgpu` composition portal:
//!
//! - [`ProjectionCalibrationOverlay`]: 4×4 perspective warp guide grid via
//!   `lumenlab_core::homography::build_warp_guide_lines` + `gpui::PathBuilder`, 4 draggable
//!   corner handles (`TL`, `TR`, `BR`, `BL`) clamped inside `[sidebar_inset..viewport_w]`
//!   with rotated off-screen pointer arrows, and a bottom calibration dock with a `⋯`
//!   popover for Guide Opacity & Nudge px.
//! - [`ProjectionSurfaceEditorOverlay`]: Clickable N-gon surface polygons, 4 white corner
//!   warp handles (`SurfaceEditMode::Warp`), and numbered amber mask cut-point handles
//!   (`SurfaceEditMode::Mask`) projected/unprojected via `compute_homography` & `invert_3x3`.

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    App, Bounds, Context, Corners, ElementId, Entity, HitboxBehavior, InteractiveElement as _,
    IntoElement, LineCap, LineJoin, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, PathBuilder, PathStyle, Pixels, Render, StrokeOptions, Styled as _, Window,
    canvas, deferred, div, fill, point, prelude::FluentBuilder as _, px, size,
};
use lumenlab_core::{
    MASK_HEIGHT, MASK_WIDTH, MaskOp, PixelMask, Point2D, SurfaceEditMode, apply_homography,
    build_warp_guide_lines, clamp01, compute_homography, denormalize_viewport_point,
    get_output_rect, get_projection_target_points, invert_3x3, normalize_viewport_point,
};

use crate::commands::AppStoreEntity;
use crate::controls::{icon_button, toggle_button};
use crate::mask_editor::{MaskTool, Pick};
use crate::theme::palette;

const HANDLE_LABELS: [&str; 4] = ["TL", "TR", "BR", "BL"];
const HANDLE_SIZE_PX: f32 = 28.0;
const HANDLE_HIT_RADIUS_PX: f32 = 18.0;
const NUDGE_STEPS: [u32; 4] = [1, 5, 10, 25];

/// Full-viewport 4-corner projector keystone calibration overlay.
pub struct ProjectionCalibrationOverlay {
    store: Entity<AppStoreEntity>,
    dragging_corner: Option<usize>,
    popover_open: bool,
}

impl ProjectionCalibrationOverlay {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            dragging_corner: None,
            popover_open: false,
        }
    }
}

impl Render for ProjectionCalibrationOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.store.read(cx);
        let proj = &snapshot.state.projection;
        if !proj.calibrating {
            return div().into_any_element();
        }

        // Overlays are mounted inside the right-column `lumen-canvas-stage`, which already
        // excludes the panels, so local canvas coordinates start at x = 0.
        let inset_left = 0.0_f32;
        let canvas_w = snapshot.state.canvas.width as f64;
        let canvas_h = snapshot.state.canvas.height as f64;
        let canvas_aspect = snapshot.state.canvas.aspect.clone();
        let stored_points = proj.points;
        let selected_corner = proj.selected_corner.min(3);
        let show_grid = proj.show_test_pattern;
        let guide_opacity = proj.guide_opacity.clamp(0.15, 1.0) as f32;
        let nudge_step = proj.nudge_step;
        let dragging = self.dragging_corner;
        let popover_open = self.popover_open;

        let store_drag = self.store.clone();
        let entity_weak = cx.entity().downgrade();

        let store_grid = self.store.clone();
        let store_done = self.store.clone();
        let store_op_down = self.store.clone();
        let store_op_up = self.store.clone();

        deferred(
            div()
                .id("lumen-projection-calibration-overlay")
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            window.insert_hitbox(bounds, HitboxBehavior::Normal)
                        },
                        move |bounds, hitbox, window, _cx| {
                            let vw = f32::from(bounds.size.width).max(1.0) as f64;
                            let vh = f32::from(bounds.size.height).max(1.0) as f64;
                            let rect = get_output_rect(vw, vh, canvas_w, canvas_h, &canvas_aspect);
                            let corners =
                                get_projection_target_points(stored_points.as_ref(), rect, vw, vh);

                            paint_calibration_guides(
                                bounds,
                                corners,
                                show_grid,
                                guide_opacity,
                                window,
                            );

                            let clamped_handles = compute_clamped_handles(
                                bounds,
                                &corners,
                                inset_left,
                                HANDLE_SIZE_PX,
                            );
                            for (idx, handle) in clamped_handles.iter().enumerate() {
                                paint_overlay_handle(
                                    *handle,
                                    idx == selected_corner || dragging == Some(idx),
                                    false,
                                    window,
                                );
                            }

                            // Pointer hit-test on corner handles
                            let store_down = store_drag.clone();
                            let weak_down = entity_weak.clone();
                            let handles_down = clamped_handles;
                            let hitbox_down = hitbox.clone();
                            window.on_mouse_event(
                                move |event: &MouseDownEvent, phase, window, cx| {
                                    if !phase.bubble()
                                        || event.button != MouseButton::Left
                                        || !hitbox_down.is_hovered(window)
                                    {
                                        return;
                                    }
                                    let mx = f32::from(event.position.x);
                                    let my = f32::from(event.position.y);
                                    if let Some(hit_idx) =
                                        find_hit_handle(&handles_down, mx, my, HANDLE_HIT_RADIUS_PX)
                                    {
                                        cx.stop_propagation();
                                        store_down.update(cx, |s, cx| {
                                            s.state.projection.selected_corner = hit_idx;
                                            cx.notify();
                                        });
                                        if let Some(ent) = weak_down.upgrade() {
                                            ent.update(cx, |this, cx| {
                                                this.dragging_corner = Some(hit_idx);
                                                cx.notify();
                                            });
                                        }
                                    }
                                },
                            );

                            let store_move = store_drag.clone();
                            let weak_move = entity_weak.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                                if !phase.bubble() {
                                    return;
                                }
                                let Some(ent) = weak_move.upgrade() else {
                                    return;
                                };
                                let Some(corner_idx) = ent.read(cx).dragging_corner else {
                                    return;
                                };
                                let local_x = (f32::from(event.position.x)
                                    - f32::from(bounds.origin.x))
                                    as f64;
                                let local_y = (f32::from(event.position.y)
                                    - f32::from(bounds.origin.y))
                                    as f64;
                                let norm = normalize_viewport_point(
                                    Point2D::new(local_x, local_y),
                                    vw,
                                    vh,
                                );
                                store_move.update(cx, |s, cx| {
                                    if s.state.projection.points.is_none() {
                                        let initial =
                                            corners.map(|p| normalize_viewport_point(p, vw, vh));
                                        s.state.set_projection_points(Some(initial));
                                    }
                                    s.state.set_projection_point(corner_idx, norm);
                                    cx.notify();
                                });
                            });

                            let weak_up = entity_weak.clone();
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                if phase.bubble()
                                    && event.button == MouseButton::Left
                                    && let Some(ent) = weak_up.upgrade()
                                    && ent.read(cx).dragging_corner.is_some()
                                {
                                    ent.update(cx, |this, cx| {
                                        this.dragging_corner = None;
                                        cx.notify();
                                    });
                                }
                            });
                        },
                    )
                    .size_full(),
                )
                // Bottom Calibration OverlayDock
                .child(
                    div()
                        .absolute()
                        .bottom(px(14.0))
                        .left(px(inset_left))
                        .right_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(6.0))
                        // Optional `⋯` Popover for Guide Opacity & Nudge px
                        .when(popover_open, |col| {
                            col.child(
                                div()
                                    .id("cal-settings-popover")
                                    .px(px(12.0))
                                    .py(px(8.0))
                                    .rounded(px(8.0))
                                    .bg(palette::panel_bg())
                                    .border_1()
                                    .border_color(palette::border_strong())
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap(px(12.0))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(palette::text_muted())
                                                    .child(format!(
                                                        "Opacity {}%",
                                                        (guide_opacity * 100.0).round() as i32
                                                    )),
                                            )
                                            .child(dock_chip(
                                                "cal-op-dec",
                                                "−",
                                                false,
                                                move |cx| {
                                                    store_op_down.update(cx, |s, cx| {
                                                        s.state.projection.guide_opacity =
                                                            (s.state.projection.guide_opacity
                                                                - 0.1)
                                                                .clamp(0.2, 1.0);
                                                        cx.notify();
                                                    });
                                                },
                                            ))
                                            .child(dock_chip(
                                                "cal-op-inc",
                                                "+",
                                                false,
                                                move |cx| {
                                                    store_op_up.update(cx, |s, cx| {
                                                        s.state.projection.guide_opacity =
                                                            (s.state.projection.guide_opacity
                                                                + 0.1)
                                                                .clamp(0.2, 1.0);
                                                        cx.notify();
                                                    });
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(palette::text_muted())
                                                    .child("Nudge"),
                                            )
                                            .children(NUDGE_STEPS.into_iter().map(|step| {
                                                let store_n = self.store.clone();
                                                dock_chip(
                                                    ElementId::Name(
                                                        format!("cal-nudge-{step}").into(),
                                                    ),
                                                    format!("{step}px"),
                                                    nudge_step == step,
                                                    move |cx| {
                                                        store_n.update(cx, |s, cx| {
                                                            s.state.projection.nudge_step = step;
                                                            cx.notify();
                                                        });
                                                    },
                                                )
                                            })),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .id("cal-overlay-dock")
                                .max_w_full()
                                .flex_wrap()
                                .justify_center()
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(10.0))
                                .bg(palette::pill_backdrop())
                                .border_1()
                                .border_color(palette::accent())
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .children(HANDLE_LABELS.iter().enumerate().map(|(i, lbl)| {
                                    let store_c = self.store.clone();
                                    dock_chip(
                                        ElementId::Name(format!("cal-corner-{i}").into()),
                                        format!("{} {}", i + 1, lbl),
                                        i == selected_corner,
                                        move |cx| {
                                            store_c.update(cx, |s, cx| {
                                                s.state.projection.selected_corner = i;
                                                cx.notify();
                                            });
                                        },
                                    )
                                }))
                                .child(dock_chip(
                                    "cal-grid-toggle",
                                    "Grid (G)",
                                    show_grid,
                                    move |cx| {
                                        store_grid.update(cx, |s, cx| {
                                            s.state.projection.show_test_pattern =
                                                !s.state.projection.show_test_pattern;
                                            cx.notify();
                                        });
                                    },
                                ))
                                .child(
                                    icon_button(
                                        "cal-more-popover-btn",
                                        IconName::SlidersHorizontal,
                                        "Guide opacity and nudge size",
                                    )
                                    .when(popover_open, |b| b.primary())
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.popover_open = !this.popover_open;
                                            cx.notify();
                                        },
                                    )),
                                )
                                .child(
                                    Button::new("cal-done-btn")
                                        .label("Done")
                                        .primary()
                                        .small()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            store_done.update(cx, |s, cx| {
                                                s.state.set_projection_calibrating(false);
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                ),
        )
        .with_priority(20)
        .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum SurfaceDragTarget {
    WarpCorner(usize),
    MaskPoint(usize),
    /// Painting, with the last painted point of the surface.
    Brush(Point2D),
}

/// Interactive multi-surface warp & N-gon mask editor overlay.
pub struct ProjectionSurfaceEditorOverlay {
    store: Entity<AppStoreEntity>,
    dragging: Option<SurfaceDragTarget>,
    /// Where the brush is, relative to the canvas.
    pointer: Option<Point2D>,
}

impl ProjectionSurfaceEditorOverlay {
    pub fn new(store: Entity<AppStoreEntity>, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        Self {
            store,
            dragging: None,
            pointer: None,
        }
    }
}

impl Render for ProjectionSurfaceEditorOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snapshot = self.store.read(cx);
        let proj = &snapshot.state.projection;
        if !proj.editing_surfaces {
            return div().into_any_element();
        }

        // Overlays are mounted inside the right-column `lumen-canvas-stage`, which already
        // excludes the panels, so local canvas coordinates start at x = 0.
        let inset_left = 0.0_f32;
        let surfaces = proj.surfaces.clone();
        let selected_id = proj
            .selected_surface_id
            .clone()
            .or_else(|| surfaces.first().map(|s| s.id.clone()));
        let canvas_state = snapshot.state.canvas.clone();
        let edit_mode = proj.surface_edit_mode;
        let selected_corner = proj.selected_corner.min(3);
        let selected_mask_idx = proj.selected_mask_point;
        let dragging = self.dragging;
        let painting = edit_mode == SurfaceEditMode::Paint;
        let mask_dock = painting
            .then(|| selected_id.clone())
            .flatten()
            .map(|id| mask_dock(&self.store, id, cx));
        let (tool, brush, op) = {
            let masks = &self.store.read(cx).masks;
            (masks.tool, masks.brush, masks.op)
        };
        let brush_at = self.pointer.filter(|_| tool == MaskTool::Brush);
        let store_paint_mode = self.store.clone();

        let store_canvas = self.store.clone();
        let entity_weak = cx.entity().downgrade();

        let store_warp_mode = self.store.clone();
        let store_mask_mode = self.store.clone();
        let store_add_pt = self.store.clone();
        let store_reset_mask = self.store.clone();
        let store_done = self.store.clone();
        let selected_id_add = selected_id.clone();
        let selected_id_reset = selected_id.clone();

        deferred(
            div()
                .id("lumen-projection-surface-editor-overlay")
                .absolute()
                .inset_0()
                .child(
                    canvas(
                        move |bounds, window, _| {
                            window.insert_hitbox(bounds, HitboxBehavior::Normal)
                        },
                        move |bounds, hitbox, window, _cx| {
                            let vw = f32::from(bounds.size.width).max(1.0) as f64;
                            let vh = f32::from(bounds.size.height).max(1.0) as f64;
                            let unit_quad = [
                                Point2D::new(0.0, 0.0),
                                Point2D::new(1.0, 0.0),
                                Point2D::new(1.0, 1.0),
                                Point2D::new(0.0, 1.0),
                            ];

                            // Shapes live inside the fitted stage, which leaves bars when the
                            // window and the canvas have different proportions.
                            let stage = get_output_rect(
                                vw,
                                vh,
                                canvas_state.width as f64,
                                canvas_state.height as f64,
                                &canvas_state.aspect,
                            );

                            let mut selected_warp_handles: Vec<ClampedHandle> = Vec::new();
                            let mut selected_mask_handles: Vec<ClampedHandle> = Vec::new();
                            let mut selected_inv_h: Option<[[f64; 3]; 3]> = None;
                            let mut surface_polygons: Vec<(String, Vec<Point2D>)> = Vec::new();

                            for surface in surfaces.iter().filter(|s| {
                                s.visible || selected_id.as_deref() == Some(s.id.as_str())
                            }) {
                                let is_selected = selected_id.as_deref() == Some(surface.id.as_str());
                                let quad_px = surface
                                    .points
                                    .map(|p| {
                                        let local =
                                            denormalize_viewport_point(p, stage.width, stage.height);
                                        Point2D::new(local.x + stage.left, local.y + stage.top)
                                    });
                                let h = compute_homography(unit_quad, quad_px);

                                let mask_screen: Vec<Point2D> = surface
                                    .mask_points
                                    .iter()
                                    .map(|uv| apply_homography(h, uv.x, uv.y))
                                    .collect();

                                // Paint surface polygon outline
                                let outline_color = if is_selected {
                                    if edit_mode == SurfaceEditMode::Mask {
                                        palette::amber_accent()
                                    } else {
                                        palette::accent()
                                    }
                                } else {
                                    palette::text_subtle()
                                };
                                paint_polygon_outline(
                                    bounds,
                                    if mask_screen.len() >= 3 {
                                        &mask_screen
                                    } else {
                                        &quad_px
                                    },
                                    outline_color,
                                    if is_selected { 2.0 } else { 1.2 },
                                    window,
                                );
                                if painting
                                    && is_selected
                                    && let Some(at) = brush_at
                                    && let Some(inv) = invert_3x3(h)
                                {
                                    let center = apply_homography(inv, at.x, at.y);
                                    let ring: Vec<Point2D> = (0..32)
                                        .map(|i| {
                                            let (sin, cos) =
                                                (f64::from(i) / 32.0 * std::f64::consts::TAU).sin_cos();
                                            let tall = MASK_WIDTH as f64 / MASK_HEIGHT as f64;
                                            apply_homography(
                                                h,
                                                center.x + cos * brush,
                                                center.y + sin * brush * tall,
                                            )
                                        })
                                        .collect();
                                    paint_polygon_outline(
                                        bounds,
                                        &ring,
                                        palette::amber_text(),
                                        1.5,
                                        window,
                                    );
                                }

                                surface_polygons.push((
                                    surface.id.clone(),
                                    if mask_screen.len() >= 3 {
                                        mask_screen.clone()
                                    } else {
                                        quad_px.to_vec()
                                    },
                                ));

                                if is_selected {
                                    selected_inv_h = invert_3x3(h);
                                    selected_warp_handles = compute_clamped_handles(
                                        bounds,
                                        &quad_px,
                                        inset_left,
                                        HANDLE_SIZE_PX,
                                    )
                                    .to_vec();
                                    selected_mask_handles = compute_clamped_handles_slice(
                                        bounds,
                                        &mask_screen,
                                        inset_left,
                                        24.0,
                                    );
                                }
                            }

                            // Paint active handles (white for warp corners, amber for mask vertices)
                            match edit_mode {
                                SurfaceEditMode::Warp => {
                                    for (idx, handle) in selected_warp_handles.iter().enumerate() {
                                        let active = idx == selected_corner
                                            || matches!(dragging, Some(SurfaceDragTarget::WarpCorner(i)) if i == idx);
                                        paint_overlay_handle(*handle, active, false, window);
                                    }
                                }
                                SurfaceEditMode::Mask => {
                                    for (idx, handle) in selected_mask_handles.iter().enumerate() {
                                        let active = idx == selected_mask_idx
                                            || matches!(dragging, Some(SurfaceDragTarget::MaskPoint(i)) if i == idx);
                                        paint_overlay_handle(*handle, active, true, window);
                                    }
                                }
                                SurfaceEditMode::Paint => {}
                            }

                            // Mouse down: hit-test handles first, then polygons to select surface
                            let store_down = store_canvas.clone();
                            let weak_down = entity_weak.clone();
                            let warp_handles = selected_warp_handles;
                            let mask_handles = selected_mask_handles;
                            let hitbox_move = hitbox.clone();
                            let painted_id = selected_id.clone();
                            let hitbox_down = hitbox.clone();
                            window.on_mouse_event(
                                move |event: &MouseDownEvent, phase, window, cx| {
                                    if !phase.bubble()
                                        || event.button != MouseButton::Left
                                        || !hitbox_down.is_hovered(window)
                                    {
                                        return;
                                    }
                                    let mx = f32::from(event.position.x);
                                    let my = f32::from(event.position.y);

                                    if painting {
                                        let (Some(sid), Some(inv_h)) = (&painted_id, selected_inv_h)
                                        else {
                                            return;
                                        };
                                        cx.stop_propagation();
                                        let at = apply_homography(
                                            inv_h,
                                            (mx - f32::from(bounds.origin.x)) as f64,
                                            (my - f32::from(bounds.origin.y)) as f64,
                                        );
                                        store_down.update(cx, |s, cx| {
                                            if let Some(kind) = tool.pick_kind() {
                                                let pick = Pick {
                                                    surface_id: sid.clone(),
                                                    at,
                                                    kind,
                                                    op,
                                                };
                                                if let Err(message) = s.pick(pick, s.masks.reach) {
                                                    s.state.notify(Some(message));
                                                }
                                            } else {
                                                s.keep_for_undo(sid);
                                                s.paint(sid, &[at], brush, op);
                                            }
                                            cx.notify();
                                        });
                                        if tool == MaskTool::Brush
                                            && let Some(ent) = weak_down.upgrade()
                                        {
                                            ent.update(cx, |this, _| {
                                                this.dragging = Some(SurfaceDragTarget::Brush(at));
                                            });
                                        }
                                        return;
                                    }

                                    let hit_target = match edit_mode {
                                        SurfaceEditMode::Warp => {
                                            find_hit_handle(&warp_handles, mx, my, HANDLE_HIT_RADIUS_PX)
                                                .map(SurfaceDragTarget::WarpCorner)
                                        }
                                        SurfaceEditMode::Mask => {
                                            find_hit_handle(&mask_handles, mx, my, HANDLE_HIT_RADIUS_PX)
                                                .map(SurfaceDragTarget::MaskPoint)
                                        }
                                        SurfaceEditMode::Paint => None,
                                    };

                                    if let Some(target) = hit_target {
                                        cx.stop_propagation();
                                        store_down.update(cx, |s, cx| {
                                            match target {
                                                SurfaceDragTarget::WarpCorner(i) => {
                                                    s.state.projection.selected_corner = i;
                                                }
                                                SurfaceDragTarget::MaskPoint(i) => {
                                                    s.state.projection.selected_mask_point = i;
                                                }
                                                SurfaceDragTarget::Brush(_) => {}
                                            }
                                            cx.notify();
                                        });
                                        if let Some(ent) = weak_down.upgrade() {
                                            ent.update(cx, |this, cx| {
                                                this.dragging = Some(target);
                                                cx.notify();
                                            });
                                        }
                                        return;
                                    }

                                    // Otherwise select clicked surface polygon
                                    let lx = (mx - f32::from(bounds.origin.x)) as f64;
                                    let ly = (my - f32::from(bounds.origin.y)) as f64;
                                    for (sid, poly) in surface_polygons.iter().rev() {
                                        if point_in_polygon(lx, ly, poly) {
                                            cx.stop_propagation();
                                            let sid_owned = sid.clone();
                                            store_down.update(cx, |s, cx| {
                                                s.state.projection.selected_surface_id =
                                                    Some(sid_owned);
                                                cx.notify();
                                            });
                                            break;
                                        }
                                    }
                                },
                            );

                            // Mouse move: drag warp corner or unprojected mask vertex
                            let store_move = store_canvas.clone();
                            let weak_move = entity_weak.clone();
                            let active_surface_id = selected_id.clone();
                            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                                if !phase.bubble() {
                                    return;
                                }
                                let Some(ent) = weak_move.upgrade() else {
                                    return;
                                };
                                if painting && tool == MaskTool::Brush {
                                    let pointer = hitbox_move.is_hovered(window).then(|| {
                                        Point2D::new(
                                            f32::from(event.position.x - bounds.origin.x) as f64,
                                            f32::from(event.position.y - bounds.origin.y) as f64,
                                        )
                                    });
                                    if ent.read(cx).pointer != pointer {
                                        ent.update(cx, |this, cx| {
                                            this.pointer = pointer;
                                            cx.notify();
                                        });
                                    }
                                }
                                let Some(target) = ent.read(cx).dragging else {
                                    return;
                                };
                                let Some(ref sid) = active_surface_id else {
                                    return;
                                };
                                let lx =
                                    (f32::from(event.position.x) - f32::from(bounds.origin.x))
                                        as f64;
                                let ly =
                                    (f32::from(event.position.y) - f32::from(bounds.origin.y))
                                        as f64;

                                match target {
                                    SurfaceDragTarget::Brush(from) => {
                                        let Some(inv_h) = selected_inv_h else {
                                            return;
                                        };
                                        let to = apply_homography(inv_h, lx, ly);
                                        ent.update(cx, |this, _| {
                                            this.dragging = Some(SurfaceDragTarget::Brush(to));
                                        });
                                        store_move.update(cx, |s, cx| {
                                            s.paint(sid, &[from, to], brush, op);
                                            cx.notify();
                                        });
                                    }
                                    SurfaceDragTarget::WarpCorner(idx) => {
                                        let norm = normalize_viewport_point(
                                            Point2D::new(lx - stage.left, ly - stage.top),
                                            stage.width,
                                            stage.height,
                                        );
                                        store_move.update(cx, |s, cx| {
                                            if let Some(surf) = s
                                                .state
                                                .projection
                                                .surfaces
                                                .iter()
                                                .find(|surf| surf.id == *sid)
                                            {
                                                let mut pts = surf.points;
                                                pts[idx] = norm;
                                                s.state.set_projection_surface_points(sid, pts);
                                                cx.notify();
                                            }
                                        });
                                    }
                                    SurfaceDragTarget::MaskPoint(idx) => {
                                        let Some(inv_h) = selected_inv_h else {
                                            return;
                                        };
                                        let uv = apply_homography(inv_h, lx, ly);
                                        let clamped = Point2D::new(clamp01(uv.x), clamp01(uv.y));
                                        store_move.update(cx, |s, cx| {
                                            if let Some(surf) = s
                                                .state
                                                .projection
                                                .surfaces
                                                .iter()
                                                .find(|surf| surf.id == *sid)
                                                && idx < surf.mask_points.len()
                                            {
                                                let mut mask = surf.mask_points.clone();
                                                mask[idx] = clamped;
                                                s.state.set_projection_surface_mask_points(sid, mask);
                                                cx.notify();
                                            }
                                        });
                                    }
                                }
                            });

                            let weak_up = entity_weak.clone();
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                if phase.bubble()
                                    && event.button == MouseButton::Left
                                    && let Some(ent) = weak_up.upgrade()
                                    && ent.read(cx).dragging.is_some()
                                {
                                    ent.update(cx, |this, cx| {
                                        this.dragging = None;
                                        cx.notify();
                                    });
                                }
                            });
                        },
                    )
                    .size_full(),
                )
                // Bottom Surface Editor Dock
                .child(
                    div()
                        .absolute()
                        .bottom(px(14.0))
                        .left(px(inset_left))
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .id("surface-editor-dock")
                                .max_w_full()
                                .px(px(12.0))
                                .py(px(7.0))
                                .rounded(px(10.0))
                                .bg(palette::pill_backdrop())
                                .border_1()
                                .border_color(if edit_mode == SurfaceEditMode::Mask {
                                    palette::amber_accent()
                                } else {
                                    palette::accent()
                                })
                                .flex()
                                .flex_row()
                                .flex_wrap()
                                .justify_center()
                                .items_center()
                                .gap(px(6.0))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(dock_chip(
                                    "surf-mode-warp",
                                    "Move corners",
                                    edit_mode == SurfaceEditMode::Warp,
                                    move |cx| {
                                        store_warp_mode.update(cx, |s, cx| {
                                            s.state.projection.surface_edit_mode =
                                                SurfaceEditMode::Warp;
                                            cx.notify();
                                        });
                                    },
                                ))
                                .child(dock_chip(
                                    "surf-mode-mask",
                                    "Cut shape",
                                    edit_mode == SurfaceEditMode::Mask,
                                    move |cx| {
                                        store_mask_mode.update(cx, |s, cx| {
                                            s.state.projection.surface_edit_mode =
                                                SurfaceEditMode::Mask;
                                            cx.notify();
                                        });
                                    },
                                ))
                                .child(dock_chip(
                                    "surf-mode-paint",
                                    "Mask",
                                    painting,
                                    move |cx| {
                                        store_paint_mode.update(cx, |s, cx| {
                                            s.edit_mask();
                                            cx.notify();
                                        });
                                    },
                                ))
                                .children(mask_dock)
                                .when(edit_mode == SurfaceEditMode::Mask, |row| {
                                    row.child(dock_chip(
                                        "surf-add-mask-pt",
                                        "Add point",
                                        false,
                                        move |cx| {
                                            if let Some(ref sid) = selected_id_add {
                                                store_add_pt.update(cx, |s, cx| {
                                                    let idx = s.state.projection.selected_mask_point;
                                                    s.state.add_projection_surface_mask_point(
                                                        sid,
                                                        idx,
                                                    );
                                                    cx.notify();
                                                });
                                            }
                                        },
                                    ))
                                    .child(dock_chip(
                                        "surf-reset-mask",
                                        "Reset cut",
                                        false,
                                        move |cx| {
                                            if let Some(ref sid) = selected_id_reset {
                                                store_reset_mask.update(cx, |s, cx| {
                                                    s.state.reset_projection_surface_mask(sid);
                                                    cx.notify();
                                                });
                                            }
                                        },
                                    ))
                                })
                                .child(
                                    Button::new("surf-editor-done-btn")
                                        .label("Done")
                                        .primary()
                                        .small()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            store_done.update(cx, |s, cx| {
                                                s.state.projection.editing_surfaces = false;
                                                cx.notify();
                                            });
                                        }),
                                ),
                        ),
                ),
        )
        .with_priority(20)
        .into_any_element()
    }
}

/// The tools for picking and painting, shown in the dock.
fn mask_dock(store: &Entity<AppStoreEntity>, surface_id: String, cx: &App) -> impl IntoElement {
    let masks = &store.read(cx).masks;
    let chip = |id: &'static str, label: &'static str, active, act: fn(&mut AppStoreEntity)| {
        let store = store.clone();
        dock_chip(id, label, active, move |cx| {
            store.update(cx, |s, cx| {
                act(s);
                cx.notify();
            });
        })
    };
    let on_surface = |id: &'static str, label, act: fn(&mut AppStoreEntity, &str)| {
        let (store, surface_id) = (store.clone(), surface_id.clone());
        dock_chip(id, label, false, move |cx| {
            store.update(cx, |s, cx| {
                act(s, &surface_id);
                cx.notify();
            });
        })
    };
    let brushing = masks.tool == MaskTool::Brush;
    let gap = || div().w(px(1.0)).h(px(18.0)).bg(palette::border_strong());
    let amount = if brushing {
        format!("Size {:.1}", masks.brush * 100.0)
    } else {
        format!("Reach {:.0}", masks.reach * 100.0)
    };

    div()
        .flex()
        .flex_row()
        .flex_wrap()
        .min_w_0()
        .justify_center()
        .items_center()
        .gap(px(6.0))
        .child(gap())
        .child(chip(
            "mask-object",
            "Object",
            masks.tool == MaskTool::Object,
            |s| {
                s.masks.tool = MaskTool::Object;
            },
        ))
        .child(chip(
            "mask-color",
            "Color",
            masks.tool == MaskTool::Color,
            |s| {
                s.masks.tool = MaskTool::Color;
            },
        ))
        .child(chip("mask-brush", "Brush", brushing, |s| {
            s.masks.tool = MaskTool::Brush;
            if s.masks.op == MaskOp::Keep {
                s.masks.op = MaskOp::Add;
            }
        }))
        .child(gap())
        .child(chip("mask-add", "Add", masks.op == MaskOp::Add, |s| {
            s.masks.op = MaskOp::Add;
        }))
        .child(chip(
            "mask-remove",
            "Remove",
            masks.op == MaskOp::Remove,
            |s| {
                s.masks.op = MaskOp::Remove;
            },
        ))
        .when(!brushing, |row| {
            row.child(chip(
                "mask-keep",
                "Keep only",
                masks.op == MaskOp::Keep,
                |s| {
                    s.masks.op = MaskOp::Keep;
                },
            ))
        })
        .child(gap())
        .child(chip("mask-less", "-", false, |s| {
            if s.masks.tool == MaskTool::Brush {
                s.masks.brush = (s.masks.brush / 1.3).max(0.001);
            } else {
                s.set_reach(s.masks.reach - 0.05);
            }
        }))
        .child(
            div()
                .w(px(64.0))
                .text_size(px(12.0))
                .text_center()
                .text_color(palette::text_primary())
                .child(amount),
        )
        .child(chip("mask-more", "+", false, |s| {
            if s.masks.tool == MaskTool::Brush {
                s.masks.brush = (s.masks.brush * 1.3).min(0.2);
            } else {
                s.set_reach(s.masks.reach + 0.05);
            }
        }))
        .child(gap())
        .child(chip("mask-undo", "Undo", false, |s| {
            s.undo_mask();
        }))
        .child(on_surface("mask-invert", "Swap", |s, id| {
            let mask = s
                .state
                .projection
                .surfaces
                .iter()
                .find(|surface| surface.id == id)
                .map(|surface| match &surface.mask {
                    Some(mask) => mask.inverted(),
                    None => PixelMask::empty(),
                });
            s.set_mask(id, mask);
        }))
        .child(on_surface("mask-clear", "Clear", |s, id| {
            s.set_mask(id, Some(PixelMask::empty()));
        }))
}

#[derive(Clone, Copy)]
struct ClampedHandle {
    drawn_x: f32,
    drawn_y: f32,
    true_x: f32,
    true_y: f32,
    offscreen: bool,
    size: f32,
}

fn compute_clamped_handles(
    bounds: Bounds<Pixels>,
    corners: &[Point2D; 4],
    inset_left: f32,
    handle_size: f32,
) -> [ClampedHandle; 4] {
    let slice = compute_clamped_handles_slice(bounds, corners, inset_left, handle_size);
    [slice[0], slice[1], slice[2], slice[3]]
}

fn compute_clamped_handles_slice(
    bounds: Bounds<Pixels>,
    points: &[Point2D],
    inset_left: f32,
    handle_size: f32,
) -> Vec<ClampedHandle> {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let vw = f32::from(bounds.size.width);
    let vh = f32::from(bounds.size.height);
    let margin = handle_size * 0.5 + 6.0;
    let min_x = ox + inset_left + margin;
    let max_x = (ox + vw - margin).max(min_x);
    let min_y = oy + margin;
    let max_y = (oy + vh - margin).max(min_y);

    points
        .iter()
        .map(|pt| {
            let true_x = ox + pt.x as f32;
            let true_y = oy + pt.y as f32;
            let drawn_x = true_x.clamp(min_x, max_x);
            let drawn_y = true_y.clamp(min_y, max_y);
            let offscreen = (drawn_x - true_x).abs() > 10.0 || (drawn_y - true_y).abs() > 10.0;
            ClampedHandle {
                drawn_x,
                drawn_y,
                true_x,
                true_y,
                offscreen,
                size: handle_size,
            }
        })
        .collect()
}

fn find_hit_handle(handles: &[ClampedHandle], mx: f32, my: f32, radius: f32) -> Option<usize> {
    let r2 = radius * radius;
    handles.iter().enumerate().find_map(|(i, h)| {
        let dx = mx - h.drawn_x;
        let dy = my - h.drawn_y;
        (dx * dx + dy * dy <= r2).then_some(i)
    })
}

fn paint_calibration_guides(
    bounds: Bounds<Pixels>,
    corners: [Point2D; 4],
    show_grid: bool,
    opacity: f32,
    window: &mut Window,
) {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);

    // 4×4 perspective warp guide lines
    if show_grid {
        let guide_lines = build_warp_guide_lines(corners, 4, 16);
        let grid_color = palette::accent().alpha(opacity * 0.55);
        for polyline in &guide_lines {
            paint_polyline(ox, oy, polyline, grid_color, 1.0, None, window);
        }

        // Diagonals
        let diag_color = palette::accent_deep().alpha(opacity * 0.55);
        paint_polyline(
            ox,
            oy,
            &[corners[0], corners[2]],
            diag_color,
            1.0,
            Some(&[px(6.0), px(6.0)]),
            window,
        );
        paint_polyline(
            ox,
            oy,
            &[corners[1], corners[3]],
            diag_color,
            1.0,
            Some(&[px(6.0), px(6.0)]),
            window,
        );
    }

    // Outer dashed quad polygon
    paint_polygon_outline(
        bounds,
        &corners,
        palette::accent_bright().alpha(opacity),
        2.0,
        window,
    );
}

fn paint_polygon_outline(
    bounds: Bounds<Pixels>,
    pts: &[Point2D],
    color: gpui_kit::Hsla,
    width: f32,
    window: &mut Window,
) {
    if pts.len() < 2 {
        return;
    }
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let mut builder = PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
    }));
    for (i, p) in pts.iter().enumerate() {
        let gp = point(px(ox + p.x as f32), px(oy + p.y as f32));
        if i == 0 {
            builder.move_to(gp);
        } else {
            builder.line_to(gp);
        }
    }
    builder.close();
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_polyline(
    ox: f32,
    oy: f32,
    pts: &[Point2D],
    color: gpui_kit::Hsla,
    width: f32,
    dash: Option<&[Pixels]>,
    window: &mut Window,
) {
    if pts.len() < 2 {
        return;
    }
    let mut builder = PathBuilder::stroke(px(width));
    if let Some(d) = dash {
        builder = builder.dash_array(d);
    }
    for (i, p) in pts.iter().enumerate() {
        let gp = point(px(ox + p.x as f32), px(oy + p.y as f32));
        if i == 0 {
            builder.move_to(gp);
        } else {
            builder.line_to(gp);
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn paint_overlay_handle(
    handle: ClampedHandle,
    highlighted: bool,
    amber: bool,
    window: &mut Window,
) {
    let r = handle.size * 0.5;
    let rect = Bounds::new(
        point(px(handle.drawn_x - r), px(handle.drawn_y - r)),
        size(px(handle.size), px(handle.size)),
    );
    let bg = match (amber, highlighted) {
        (true, true) => palette::amber_text(),
        (true, false) => palette::amber_accent(),
        (false, true) => palette::accent_bright(),
        (false, false) => palette::pill_backdrop(),
    };
    let border = if amber {
        palette::amber_text()
    } else if highlighted {
        palette::accent_bright()
    } else {
        palette::accent()
    };

    window.paint_quad(gpui_kit::quad(
        rect,
        Corners::all(px(r)),
        bg,
        gpui_kit::Edges::all(px(2.0)),
        border,
        gpui_kit::BorderStyle::Solid,
    ));

    // Center dot
    let dot_r = 3.0;
    let dot_rect = Bounds::new(
        point(px(handle.drawn_x - dot_r), px(handle.drawn_y - dot_r)),
        size(px(dot_r * 2.0), px(dot_r * 2.0)),
    );
    window.paint_quad(
        fill(
            dot_rect,
            if highlighted || amber {
                palette::dark_ink()
            } else {
                palette::accent_bright()
            },
        )
        .corner_radii(Corners::all(px(dot_r))),
    );

    // Rotated amber directional triangle pointing toward true off-screen corner
    if handle.offscreen {
        let angle = (handle.true_y - handle.drawn_y).atan2(handle.true_x - handle.drawn_x);
        let tip_dist = r + 11.0;
        let base_dist = r + 4.0;
        let wing = 4.5_f32;
        let cos_a = angle.cos();
        let sin_a = angle.sin();
        let perp_x = -sin_a * wing;
        let perp_y = cos_a * wing;

        let tip = point(
            px(handle.drawn_x + cos_a * tip_dist),
            px(handle.drawn_y + sin_a * tip_dist),
        );
        let left = point(
            px(handle.drawn_x + cos_a * base_dist + perp_x),
            px(handle.drawn_y + sin_a * base_dist + perp_y),
        );
        let right = point(
            px(handle.drawn_x + cos_a * base_dist - perp_x),
            px(handle.drawn_y + sin_a * base_dist - perp_y),
        );
        let mut arrow = PathBuilder::fill();
        arrow.move_to(tip);
        arrow.line_to(left);
        arrow.line_to(right);
        arrow.close();
        if let Ok(path) = arrow.build() {
            window.paint_path(path, palette::amber_text());
        }
    }
}

fn point_in_polygon(x: f64, y: f64, poly: &[Point2D]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let xi = poly[i].x;
        let yi = poly[i].y;
        let xj = poly[j].x;
        let yj = poly[j].y;
        let intersects =
            ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / ((yj - yi) + 1e-12) + xi);
        if intersects {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dock_chip(
    id: impl Into<ElementId>,
    label: impl Into<gpui_kit::SharedString>,
    active: bool,
    on_click: impl Fn(&mut App) + 'static,
) -> impl IntoElement {
    toggle_button(id, label, active).on_click(move |_, _, cx| {
        cx.stop_propagation();
        on_click(cx);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_in_polygon_detects_inside_and_outside() {
        let square = vec![
            Point2D::new(10.0, 10.0),
            Point2D::new(110.0, 10.0),
            Point2D::new(110.0, 110.0),
            Point2D::new(10.0, 110.0),
        ];
        assert!(point_in_polygon(50.0, 50.0, &square));
        assert!(!point_in_polygon(5.0, 50.0, &square));
        assert!(!point_in_polygon(150.0, 50.0, &square));
    }

    const INSET: f32 = 320.0;

    #[test]
    fn clamped_handles_flag_offscreen_points_behind_sidebar() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1280.0), px(720.0)));
        let corners = [
            Point2D::new(40.0, 40.0), // behind the sidebar
            Point2D::new(1200.0, 40.0),
            Point2D::new(1200.0, 680.0),
            Point2D::new(400.0, 680.0),
        ];
        let handles = compute_clamped_handles(bounds, &corners, INSET, HANDLE_SIZE_PX);
        assert!(handles[0].offscreen);
        assert!(handles[0].drawn_x >= INSET + HANDLE_SIZE_PX * 0.5);
        assert!(!handles[1].offscreen);
        assert!(!handles[2].offscreen);
        assert!(!handles[3].offscreen);
    }
}
