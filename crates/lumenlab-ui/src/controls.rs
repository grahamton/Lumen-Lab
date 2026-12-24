//! Shared builders over native `gpui-component` controls so every panel uses the same
//! button sizes, selected styling, `InfoBar` hover help and store-update plumbing.

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants as _};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::switch::Switch;
use gpui_kit::{
    App, ClickEvent, Context, Div, ElementId, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, prelude::FluentBuilder as _, px,
};

use crate::commands::AppStoreEntity;
use crate::theme::palette;

pub(crate) type Store = Entity<AppStoreEntity>;

/// Shows `key`'s help entry in the bottom `InfoBar` while the control is hovered.
pub(crate) fn hover_help(
    store: &Store,
    key: &'static str,
) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |hovered, _, cx| {
        store.update(cx, |s, cx| {
            s.set_hover_help(hovered.then(|| key.to_string()), cx);
        });
    }
}

/// Click handler that mutates the store and notifies once.
pub(crate) fn act(
    store: &Store,
    f: impl Fn(&mut AppStoreEntity, &mut Context<AppStoreEntity>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let store = store.clone();
    move |_, _, cx| {
        cx.stop_propagation();
        store.update(cx, |s, cx| {
            f(s, cx);
            cx.notify();
        });
    }
}

/// Standard outlined text button.
pub(crate) fn text_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).label(label).outline().small()
}

/// Text button that turns light while `active`.
pub(crate) fn toggle_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Button {
    Button::new(id)
        .label(label)
        .small()
        .toggled(active)
        .map(|b| if active { b.primary() } else { b.outline() })
}

/// Borderless icon button. The tooltip doubles as its accessible name.
///
/// Do not add `on_hover`: the tooltip already owns the element's only hover listener and a
/// second one panics in debug builds.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    tooltip: impl Into<SharedString>,
) -> Button {
    Button::new(id).icon(icon).tooltip(tooltip).ghost().small()
}

/// Checkable menu entry that mutates the store.
pub(crate) fn menu_item(
    store: &Store,
    label: impl Into<SharedString>,
    checked: bool,
    f: impl Fn(&mut AppStoreEntity, &mut Context<AppStoreEntity>) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(act(store, f))
}

/// Full-width single-choice segmented control. Options are `(id, label, help key, value)`.
pub(crate) fn segmented<T: Copy + PartialEq + 'static>(
    store: &Store,
    group_id: &'static str,
    current: T,
    options: &[(&'static str, &'static str, &'static str, T)],
    set: impl Fn(&mut AppStoreEntity, T) + Clone + 'static,
) -> ButtonGroup {
    ButtonGroup::new(group_id)
        .w_full()
        .children(options.iter().map(|&(id, label, help, value)| {
            let set = set.clone();
            toggle_button(id, label, current == value)
                .compact()
                .flex_1()
                .on_hover(hover_help(store, help))
                .on_click(act(store, move |s, _| set(s, value)))
        }))
}

/// Label on the left, native switch on the right.
pub(crate) fn toggle_row(
    store: &Store,
    id: &'static str,
    label: &'static str,
    help: &'static str,
    checked: bool,
    set: impl Fn(&mut AppStoreEntity, bool) + 'static,
) -> impl IntoElement {
    let store_set = store.clone();
    div()
        .id(ElementId::Name(format!("row-{id}").into()))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .h(px(28.0))
        .on_hover(hover_help(store, help))
        .child(field_label(label))
        .child(
            Switch::new(id)
                .small()
                .checked(checked)
                .on_change(move |val, _, cx| {
                    store_set.update(cx, |s, cx| {
                        set(s, *val);
                        cx.notify();
                    });
                }),
        )
}

/// Muted label for a control.
pub(crate) fn field_label(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .text_color(palette::text_muted())
        .child(text.into())
}

/// Bright heading for a group of controls.
pub(crate) fn heading(text: impl Into<SharedString>) -> impl IntoElement {
    div()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(palette::text_primary())
        .child(text.into())
}

/// The top of a panel: its title on the left, with a dot while the panel is `in_use`. Add
/// `icon_button`s as children, they go to the right.
pub(crate) fn panel_header(title: impl Into<SharedString>, in_use: bool) -> Div {
    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .h(px(36.0))
        .pl(px(12.0))
        .pr(px(4.0))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .when(in_use, |row| {
                    let dot = div().size(px(7.0)).flex_shrink_0().rounded(px(999.0));
                    row.child(dot.bg(palette::accent_bright()))
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(palette::text_primary())
                        .child(title.into()),
                ),
        )
}
