//! Colors and font of the interface. It is grey so that it does not compete with the picture:
//! color only shows what the music moves, and warnings.

use std::borrow::Cow;

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, hsla, px, rgba};
use lumenlab_core::{HitPart, Mover};

/// The font of the interface. Its license is next to the font files.
pub const FONT: &str = "Archivo";
/// The narrow cut, for labels in tight places.
pub const FONT_NARROW: &str = "ArchivoSlim";

const FONT_FILES: [&[u8]; 6] = [
    include_bytes!("../assets/fonts/Archivo-Regular.ttf"),
    include_bytes!("../assets/fonts/Archivo-Medium.ttf"),
    include_bytes!("../assets/fonts/Archivo-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Archivo-Bold.ttf"),
    include_bytes!("../assets/fonts/ArchivoSlim-Regular.ttf"),
    include_bytes!("../assets/fonts/ArchivoSlim-SemiBold.ttf"),
];

/// The colors of the interface.
pub mod palette {
    use super::*;

    /// Pure OLED black canvas backdrop (`#000000`).
    #[inline]
    pub fn canvas_black() -> Hsla {
        rgba(0x0000_00ff).into()
    }

    /// Behind the controls (`#1f1f1f`).
    #[inline]
    pub fn sidebar_bg() -> Hsla {
        rgba(0x1f1f_1fff).into()
    }

    /// Behind the panels (`#101010`).
    #[inline]
    pub fn desk() -> Hsla {
        rgba(0x1010_10ff).into()
    }

    /// A panel (`#1f1f1f`).
    #[inline]
    pub fn panel_bg() -> Hsla {
        rgba(0x1f1f_1fff).into()
    }

    /// A panel below the picture, a step lighter than the ones beside it (`#262626`).
    #[inline]
    pub fn console_bg() -> Hsla {
        rgba(0x2626_26ff).into()
    }

    /// Buttons, menus and cards on a panel (`#2e2e2e`).
    #[inline]
    pub fn surface_elevated() -> Hsla {
        rgba(0x2e2e_2eff).into()
    }

    /// What the pointer is over (`#3c3c3c`).
    #[inline]
    pub fn surface_hover() -> Hsla {
        rgba(0x3c3c_3cff).into()
    }

    /// The well of a fader or a meter (`#0b0b0b`).
    #[inline]
    pub fn well() -> Hsla {
        rgba(0x0b0b_0bff).into()
    }

    /// The filled part of a fader (`#5c5c5c`). Quiet, so that the cap stands out on it.
    #[inline]
    pub fn fader_fill() -> Hsla {
        rgba(0x5c5c_5cff).into()
    }

    /// The same while the fader is used (`#747474`).
    #[inline]
    pub fn fader_fill_active() -> Hsla {
        rgba(0x7474_74ff).into()
    }

    /// The cap of a fader that is off (`#6a6a6a`).
    #[inline]
    pub fn cap_off() -> Hsla {
        rgba(0x6a6a_6aff).into()
    }

    /// The shadow under the cap of a fader.
    #[inline]
    pub fn cap_shadow() -> Hsla {
        rgba(0x0000_0099).into()
    }

    /// Quiet lines between things (`#3a3a3a`).
    #[inline]
    pub fn border_subtle() -> Hsla {
        rgba(0x3a3a_3aff).into()
    }

    /// Lines around controls, and empty slider tracks (`#5a5a5a`).
    #[inline]
    pub fn border_strong() -> Hsla {
        rgba(0x5a5a_5aff).into()
    }

    /// Main text (`#e8e8e8`).
    #[inline]
    pub fn text_primary() -> Hsla {
        rgba(0xe8e8_e8ff).into()
    }

    /// Labels and tips (`#c4c4c4`).
    #[inline]
    pub fn text_muted() -> Hsla {
        rgba(0xc4c4_c4ff).into()
    }

    /// Text of things that are off (`#a8a8a8`).
    #[inline]
    pub fn text_subtle() -> Hsla {
        rgba(0xa8a8_a8ff).into()
    }

    /// What is on or selected (`#e8e8e8`). Light grey, as color belongs to the picture.
    #[inline]
    pub fn accent() -> Hsla {
        rgba(0xe8e8_e8ff).into()
    }

    /// What is being used right now (`#ffffff`).
    #[inline]
    pub fn accent_bright() -> Hsla {
        rgba(0xffff_ffff).into()
    }

    /// What is pressed (`#d0d0d0`).
    #[inline]
    pub fn accent_deep() -> Hsla {
        rgba(0xd0d0_d0ff).into()
    }

    /// Behind a selected row or an armed control.
    #[inline]
    pub fn accent_tint() -> Hsla {
        rgba(0xffff_ff1f).into()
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
        rgba(0xe06a_35ff).into()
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

    /// Rose: deleting things, and what went wrong (`#ff7a8c`).
    #[inline]
    pub fn rose_accent() -> Hsla {
        rgba(0xff7a_8cff).into()
    }

    /// Red: recording (`#ff6b6b`).
    #[inline]
    pub fn red_live() -> Hsla {
        rgba(0xff6b_6bff).into()
    }

    /// Subtle rose tint for armed destructive confirmation (`rgba(136, 19, 55, 0.35)`).
    #[inline]
    pub fn rose_tint() -> Hsla {
        rgba(0x8813_3759).into()
    }

    /// Pure black foreground on light buttons and badges.
    #[inline]
    pub fn dark_ink() -> Hsla {
        hsla(0.0, 0.0, 0.04, 1.0)
    }
}

/// Initializes `gpui-kit`, immediately switches to `ThemeMode::Dark`, and tunes
/// the theme colors to Lumen Lab's grey palette and the Archivo font.
///
/// Must be called once inside `gpui_kit::application().run(|cx| ...)` before
/// opening any windows.
pub fn init_lumen_ui(cx: &mut App) {
    gpui_kit::init(cx);
    Theme::change(ThemeMode::Dark, None, cx);
    let fonts = FONT_FILES.map(Cow::Borrowed).to_vec();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::error!("could not load the font: {err}");
    }
    // The window only repaints on input or state changes (see `request_win32_redraw` in the app),
    // so spring animations would stop halfway. Jump straight to their end state instead.
    cx.set_reduce_motion(true);

    // `Theme::update` keeps the component tokens in step with every color set here.
    Theme::update(cx, |theme| {
        // Component sizes are in rems, so this sets the density of the whole panel.
        theme.font_family = FONT.into();
        theme.font_size = px(14.0);
        theme.radius = px(5.0);

        let c = &mut theme.colors;
        c.background = palette::canvas_black();
        c.foreground = palette::text_primary();
        c.sidebar = palette::sidebar_bg();
        c.sidebar_foreground = palette::text_primary();
        c.sidebar_border = palette::border_subtle();
        c.sidebar_primary = palette::accent();
        c.sidebar_primary_foreground = palette::dark_ink();
        c.sidebar_accent = palette::surface_hover();
        c.sidebar_accent_foreground = palette::text_primary();

        c.border = palette::border_subtle();
        c.input = palette::border_strong();
        c.muted = palette::surface_elevated();
        c.muted_foreground = palette::text_muted();
        c.popover = palette::surface_elevated();
        c.popover_foreground = palette::text_primary();

        c.primary = palette::accent();
        c.primary_hover = palette::accent_bright();
        c.primary_active = palette::accent_deep();
        c.primary_foreground = palette::dark_ink();
        c.button_primary = palette::accent();
        c.button_primary_hover = palette::accent_bright();
        c.button_primary_active = palette::accent_deep();
        c.button_primary_foreground = palette::dark_ink();
        c.ring = palette::accent();
        c.caret = palette::accent();

        c.secondary = palette::surface_elevated();
        c.secondary_hover = palette::surface_hover();
        c.secondary_active = palette::border_strong();
        c.secondary_foreground = palette::text_primary();
        c.accent = palette::surface_hover();
        c.accent_foreground = palette::text_primary();
        c.button_foreground = palette::text_primary();

        c.tab_foreground = palette::text_muted();
        c.tab_active_foreground = palette::accent_bright();

        c.slider_bar = palette::accent();
        c.slider_thumb = palette::accent_bright();
        c.switch = palette::border_strong();
        // Dark, to show on both the grey and the light side.
        c.switch_thumb = palette::dark_ink();
        c.progress_bar = palette::accent();

        c.danger = palette::rose_accent();
        c.warning = palette::amber_accent();
        c.success = palette::emerald_accent();
    });
}

#[cfg(test)]
mod tests {
    use super::palette::*;
    use gpui_kit::{Hsla, Rgba};

    fn contrast(text: Hsla, behind: Hsla) -> f32 {
        let light = |color: Hsla| {
            let c = Rgba::from(color);
            let part = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * part(c.r) + 0.7152 * part(c.g) + 0.0722 * part(c.b)
        };
        let (a, b) = (light(text), light(behind));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn all_text_is_easy_to_read() {
        let greys = [
            ("panel", panel_bg()),
            ("console", console_bg()),
            ("button", surface_elevated()),
            ("hover", surface_hover()),
        ];
        let texts = [
            ("main", text_primary()),
            ("muted", text_muted()),
            ("subtle", text_subtle()),
        ];
        for (on, behind) in greys {
            for (name, text) in texts {
                let ratio = contrast(text, behind);
                assert!(ratio >= 4.5, "{name} text on {on}: {ratio:.2}");
            }
        }
        let colors = [
            ("rose", rose_accent()),
            ("red", red_live()),
            ("amber", amber_text()),
            ("green", emerald_accent()),
            ("kick", music_kick()),
            ("bass", music_bass()),
            ("mids", music_mids()),
            ("highs", music_highs()),
            ("spin", spin()),
        ];
        for (name, text) in colors {
            let ratio = contrast(text, panel_bg());
            assert!(ratio >= 4.5, "{name} text on a panel: {ratio:.2}");
        }
        for light in [accent(), accent_bright(), accent_deep()] {
            assert!(contrast(dark_ink(), light) >= 4.5);
        }
    }
}
