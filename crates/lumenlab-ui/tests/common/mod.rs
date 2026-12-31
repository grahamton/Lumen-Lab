//! A window with the panels, for the tests that click in them.

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Render, Styled as _, TestAppContext,
    TestSupportExt as _, Window, div, px, size,
};
use lumenlab_core::create_starter_state;
use lumenlab_ui::{AppStoreEntity, CONTEXT_WORKSPACE, PanelsShell, bind_lumen_keys, init_lumen_ui};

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

pub fn open_workspace(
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

pub fn click(cx: &mut TestAppContext, window: AnyWindowHandle, id: impl Into<ElementId>) {
    let id = id.into();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
}

/// Where `id` is, or `None` if it is not on screen.
pub fn place(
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
