//! Dark-room VJ theme initialization and Lumen Lab semantic palette for `gpui-kit`.

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, hsla, px, rgba};
use lumenlab_core::{HitPart, Mover};

/// Standard width of the left instrument control sidebar in logical pixels.
pub const SIDEBAR_WIDTH_PX: f32 = 320.0;

/// Lumen Lab instrument palette matching the dark-room VJ visual aesthetic.
pub mod palette {
    use super::*;

    /// Pure OLED black canvas backdrop (`#000000`).
    #[inline]
    pub fn canvas_black() -> Hsla {
        rgba(0x0000_00ff).into()
    }

    /// Translucent instrument sidebar backdrop (`#09090b` @ 94% alpha).
    #[inline]
    pub fn sidebar_bg() -> Hsla {
        rgba(0x0909_0bf0).into()
    }

    /// Solid dark panel surface (`#09090b`).
    #[inline]
    pub fn panel_bg() -> Hsla {
        rgba(0x0909_0bff).into()
    }

    /// Elevated control surface (`#18181b`).
    #[inline]
    pub fn surface_elevated() -> Hsla {
        rgba(0x1818_1bff).into()
    }

    /// Hover surface (`#27272a`).
    #[inline]
    pub fn surface_hover() -> Hsla {
        rgba(0x2727_2aff).into()
    }

    /// Subtle dark border (`#27272a`).
    #[inline]
    pub fn border_subtle() -> Hsla {
        rgba(0x2727_2aff).into()
    }

    /// Strong border (`#3f3f46`).
    #[inline]
    pub fn border_strong() -> Hsla {
        rgba(0x3f3f_46ff).into()
    }

    /// Primary bright label text (`#f4f4f5`).
    #[inline]
    pub fn text_primary() -> Hsla {
        rgba(0xf4f4_f5ff).into()
    }

    /// Secondary control label text (`#a1a1aa`).
    #[inline]
    pub fn text_muted() -> Hsla {
        rgba(0xa1a1_aaff).into()
    }

    /// Subtle metadata / inactive text (`#71717a`).
    #[inline]
    pub fn text_subtle() -> Hsla {
        rgba(0x7171_7aff).into()
    }

    /// Primary cyan accent (`#22d3ee`).
    #[inline]
    pub fn cyan_accent() -> Hsla {
        rgba(0x22d3_eeff).into()
    }

    /// Bright cyan highlight (`#67e8f9`).
    #[inline]
    pub fn cyan_bright() -> Hsla {
        rgba(0x67e8_f9ff).into()
    }

    /// Deeper cyan hover/active (`#06b6d4`).
    #[inline]
    pub fn cyan_deep() -> Hsla {
        rgba(0x06b6_d4ff).into()
    }

    /// Translucent cyan tint for armed MIDI learn / selected chips (`rgba(8, 51, 68, 0.45)`).
    #[inline]
    pub fn cyan_tint() -> Hsla {
        rgba(0x0833_4473).into()
    }

    /// Amber accent for MIDI mapping pills, blackout pill & mask cut-points (`#f59e0b`).
    #[inline]
    pub fn amber_accent() -> Hsla {
        rgba(0xf59e_0bff).into()
    }

    /// Bright amber text (`#fcd34d`).
    #[inline]
    pub fn amber_text() -> Hsla {
        rgba(0xfcd3_4dff).into()
    }

    /// Orange: what the kick drum moves.
    #[inline]
    pub fn music_kick() -> Hsla {
        rgba(0xff7a_3dff).into()
    }

    /// Dark orange: what the bass moves.
    #[inline]
    pub fn music_bass() -> Hsla {
        rgba(0xd960_2bff).into()
    }

    /// Yellow: what the mids move.
    #[inline]
    pub fn music_mids() -> Hsla {
        rgba(0xf2d0_4bff).into()
    }

    /// Pink: what the highs move.
    #[inline]
    pub fn music_highs() -> Hsla {
        rgba(0xed93_b1ff).into()
    }

    /// Mint: what spins by itself.
    #[inline]
    pub fn spin() -> Hsla {
        rgba(0x9fe1_cbff).into()
    }

    /// The color of what `mover` does.
    pub fn mover(mover: &Mover) -> Hsla {
        match mover {
            Mover::Spin { .. } => spin(),
            Mover::Hit { part, .. } => match part {
                HitPart::Kick => music_kick(),
                HitPart::Bass => music_bass(),
                HitPart::Mids => music_mids(),
                HitPart::Highs => music_highs(),
            },
        }
    }

    /// Translucent amber pill backdrop (`rgba(0, 0, 0, 0.82)`).
    #[inline]
    pub fn pill_backdrop() -> Hsla {
        rgba(0x0000_00d1).into()
    }

    /// Emerald live/mid-band accent (`#10b981`).
    #[inline]
    pub fn emerald_accent() -> Hsla {
        rgba(0x10b9_81ff).into()
    }

    /// Rose destructive/armed accent (`#f43f5e`).
    #[inline]
    pub fn rose_accent() -> Hsla {
        rgba(0xf43f_5eff).into()
    }

    /// Live recording red indicator (`#ef4444`).
    #[inline]
    pub fn red_live() -> Hsla {
        rgba(0xef44_44ff).into()
    }

    /// Subtle rose tint for armed destructive confirmation (`rgba(136, 19, 55, 0.35)`).
    #[inline]
    pub fn rose_tint() -> Hsla {
        rgba(0x8813_3759).into()
    }

    /// Pure black foreground for high-contrast cyan/amber badges.
    #[inline]
    pub fn dark_ink() -> Hsla {
        hsla(0.0, 0.0, 0.04, 1.0)
    }
}

/// Initializes `gpui-kit`, immediately switches to `ThemeMode::Dark`, and tunes
/// semantic theme colors to Lumen Lab's OLED-black + cyan instrument palette.
///
/// Must be called once inside `gpui_kit::application().run(|cx| ...)` before
/// opening any windows.
pub fn init_lumen_ui(cx: &mut App) {
    gpui_kit::init(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    // The window only repaints on input or state changes (see `request_win32_redraw` in the app),
    // so spring animations would stop halfway. Jump straight to their end state instead.
    cx.set_reduce_motion(true);

    // `Theme::update` keeps the component tokens in step with every color set here.
    Theme::update(cx, |theme| {
        // Component sizes are in rems, so this sets the density of the whole panel.
        theme.font_size = px(14.0);
        theme.radius = px(5.0);

        let c = &mut theme.colors;
        c.background = palette::canvas_black();
        c.foreground = palette::text_primary();
        c.sidebar = palette::sidebar_bg();
        c.sidebar_foreground = palette::text_primary();
        c.sidebar_border = palette::border_subtle();
        c.sidebar_primary = palette::cyan_accent();
        c.sidebar_primary_foreground = palette::dark_ink();
        c.sidebar_accent = palette::surface_hover();
        c.sidebar_accent_foreground = palette::text_primary();

        c.border = palette::border_subtle();
        c.input = palette::border_strong();
        c.muted = palette::surface_elevated();
        c.muted_foreground = palette::text_muted();
        c.popover = palette::surface_elevated();
        c.popover_foreground = palette::text_primary();

        c.primary = palette::cyan_accent();
        c.primary_hover = palette::cyan_bright();
        c.primary_active = palette::cyan_deep();
        c.primary_foreground = palette::dark_ink();
        c.button_primary = palette::cyan_accent();
        c.button_primary_hover = palette::cyan_bright();
        c.button_primary_active = palette::cyan_deep();
        c.button_primary_foreground = palette::dark_ink();
        c.ring = palette::cyan_accent();
        c.caret = palette::cyan_accent();

        c.secondary = palette::surface_elevated();
        c.secondary_hover = palette::surface_hover();
        c.secondary_active = palette::border_strong();
        c.secondary_foreground = palette::text_primary();
        c.accent = palette::surface_hover();
        c.accent_foreground = palette::text_primary();
        c.button_foreground = palette::text_primary();

        c.tab_foreground = palette::text_muted();
        c.tab_active_foreground = palette::cyan_bright();

        c.slider_bar = palette::cyan_accent();
        c.slider_thumb = palette::cyan_bright();
        c.switch = palette::border_strong();
        c.switch_thumb = palette::text_primary();
        c.progress_bar = palette::cyan_accent();

        c.danger = palette::rose_accent();
        c.warning = palette::amber_accent();
        c.success = palette::emerald_accent();
    });
}
