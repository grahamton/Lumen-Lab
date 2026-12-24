//! The MCP button in the top bar and what it opens: the switch of the server, what clients may
//! see, how to connect and the last request.

use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    App, ClipboardItem, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, deferred, div,
    prelude::FluentBuilder as _, px,
};

use crate::commands::{AppStoreEntity, UiCommand};
use crate::controls::{
    act, field_label, heading, hover_help, icon_button, text_button, toggle_row,
};
use crate::theme::palette;

/// Where MCP clients on this computer connect.
pub const ASSISTANT_PORT: u16 = 47810;

/// What an MCP client asked for last.
#[derive(Clone, Debug)]
pub struct McpRequest {
    pub name: String,
    pub failed: bool,
    pub at: Instant,
}

impl McpRequest {
    /// Such as "Change the main visual, 12 s ago".
    pub fn describe(&self, now: Instant) -> String {
        let failed = if self.failed { " (failed)" } else { "" };
        let age = age(now.saturating_duration_since(self.at));
        format!("{}{failed}, {age}", self.name)
    }
}

fn age(since: Duration) -> String {
    match since.as_secs() {
        0..=4 => "just now".to_string(),
        s @ 5..=59 => format!("{s} s ago"),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

/// The button, lit while the server is on, with the open panel under it.
pub(crate) fn render_mcp_button(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let snapshot = store.read(cx);
    let enabled = snapshot.state.ui.assistant_enabled;
    let open = snapshot.mcp_open;
    div()
        .relative()
        .flex_shrink_0()
        .child(
            Button::new("top-mcp-btn")
                .icon(IconName::Plug)
                .label("MCP")
                .small()
                .toggled(enabled)
                .map(|b| if enabled { b.primary() } else { b.ghost() })
                .on_hover(hover_help(store, "ui.mcp"))
                .on_click(act(store, |s, _| {
                    s.mcp_open = !s.mcp_open;
                    s.panels_menu = false;
                    s.tempo_open = false;
                })),
        )
        .when(open, |el| el.child(render_mcp_panel(store, cx)))
}

/// Covers the window below the open panel, so that a click beside it closes it.
pub(crate) fn render_mcp_backdrop(store: &Entity<AppStoreEntity>) -> impl IntoElement {
    deferred(
        div()
            .id("mcp-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_click(act(store, |s, _| s.mcp_open = false)),
    )
    .with_priority(27)
}

fn render_mcp_panel(store: &Entity<AppStoreEntity>, cx: &App) -> impl IntoElement {
    let snapshot = store.read(cx);
    let enabled = snapshot.state.ui.assistant_enabled;
    let endpoint = format!("http://127.0.0.1:{ASSISTANT_PORT}/mcp");
    let command = format!("claude mcp add --transport http --scope user lumenlab {endpoint}");
    let last = (snapshot.last_request.as_ref())
        .map_or_else(|| "None yet".to_string(), |r| r.describe(Instant::now()));
    let value = |text: String| {
        div()
            .min_w_0()
            .truncate()
            .text_size(px(12.0))
            .text_color(palette::text_primary())
            .child(text)
    };
    let row = || {
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .h(px(28.0))
    };

    deferred(
        div()
            .id("mcp-panel")
            .test_support()
            .occlude()
            .on_click(|_, _, cx| cx.stop_propagation())
            .absolute()
            .top(px(32.0))
            .right_0()
            .w(px(360.0))
            .p(px(12.0))
            .rounded(px(6.0))
            .bg(palette::surface_elevated())
            .border_1()
            .border_color(palette::border_strong())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(heading("MCP Server"))
            .child(toggle_row(
                store,
                "mcp-enable",
                "Enable MCP server",
                "mcp.enable",
                enabled,
                |s, on| {
                    s.state.ui.assistant_enabled = on;
                    s.share_pictures = false;
                    s.share_look = false;
                    s.last_request = None;
                },
            ))
            .when(enabled, |col| {
                col.child(toggle_row(
                    store,
                    "mcp-share-output",
                    "Share live output",
                    "mcp.share-output",
                    snapshot.share_look,
                    |s, on| s.share_look = on,
                ))
                .child(toggle_row(
                    store,
                    "mcp-share-room",
                    "Share room and scan images",
                    "mcp.share-room",
                    snapshot.share_pictures,
                    |s, on| s.share_pictures = on,
                ))
                .child(
                    row().child(field_label("Endpoint")).child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(4.0))
                            .child(value(endpoint.clone()))
                            .child(
                                icon_button("mcp-copy-endpoint", IconName::Copy, "Copy endpoint")
                                    .on_click(copy(store, endpoint, "Endpoint copied")),
                            ),
                    ),
                )
                .child(row().child(field_label("Last request")).child(value(last)))
                .child(
                    text_button("mcp-copy-command", "Copy Claude Code setup command")
                        .icon(IconName::Copy)
                        .on_hover(hover_help(store, "mcp.copy-command"))
                        .on_click(copy(store, command, "Setup command copied")),
                )
            }),
    )
    .with_priority(28)
}

/// Click handler that copies `text` and says so.
fn copy(
    store: &Entity<AppStoreEntity>,
    text: String,
    done: &'static str,
) -> impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut App) + 'static {
    act(store, move |s, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        s.emit_command(UiCommand::TriggerToast(done.into()), cx);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_was_asked_last_and_when() {
        let at = Instant::now();
        let mut request = McpRequest {
            name: "Read the show".into(),
            failed: false,
            at,
        };
        for (seconds, expected) in [
            (0, "Read the show, just now"),
            (12, "Read the show, 12 s ago"),
            (125, "Read the show, 2 min ago"),
            (7200, "Read the show, 2 h ago"),
        ] {
            assert_eq!(
                request.describe(at + Duration::from_secs(seconds)),
                expected
            );
        }
        request.failed = true;
        assert_eq!(request.describe(at), "Read the show (failed), just now");
    }
}
