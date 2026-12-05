//! The design tokens of `DESIGN.md` for the window: Sumi (dark) and Kinari (light), chosen in
//! the window or following the system (自動).

use std::sync::Arc;

use gpui::{FontFeatures, Hsla, Pixels, WindowAppearance, px, rgb, rgba};

use crate::settings::ThemeChoice;

pub const SP_1: Pixels = px(4.);
pub const SP_2: Pixels = px(8.);
pub const SP_3: Pixels = px(12.);
pub const SP_4: Pixels = px(16.);
pub const SP_5: Pixels = px(24.);

pub const RADIUS_SM: Pixels = px(6.);

/// The sizes of the typography roles: title, body, label and body-sm.
pub const FS_TITLE: Pixels = px(17.);
pub const FS_BODY: Pixels = px(16.);
pub const FS_LABEL: Pixels = px(15.);
pub const FS_SM: Pixels = px(14.);

/// The single-row fixed header height.
pub const HEADER_HEIGHT: Pixels = px(44.);
/// The bar of progress: 8px high.
pub const PROGRESS_HEIGHT: Pixels = px(8.);
/// The bar along the right edge of a page taller than the window: a 6px thumb in it.
pub const SCROLLBAR: Pixels = px(10.);
/// The box of log lines shows about eight lines of body-sm, then scrolls.
pub const LOG_HEIGHT: Pixels = px(184.);

/// The padding of a button: 8px above and below, 14px at the sides.
pub const BUTTON_PAD_Y: Pixels = px(8.);
pub const BUTTON_PAD_X: Pixels = px(14.);

/// A switch's track.
pub const SWITCH_WIDTH: Pixels = px(36.);
pub const SWITCH_HEIGHT: Pixels = px(20.);

/// A field of a number, such as a port: as wide as a few digits.
pub const NUMBER_FIELD: Pixels = px(96.);

/// The system's UI font, for the design's `system-ui`: Yu Gothic UI has the Japanese of the
/// window on Windows.
#[cfg(windows)]
pub const FONT: &str = "Yu Gothic UI";
#[cfg(not(windows))]
pub const FONT: &str = ".SystemUIFont";

/// Tabular numerals (`tnum`) for byte sizes, versions, ports, and elapsed times.
#[must_use]
pub fn tabular() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub surface: Hsla,
    pub surface_raised: Hsla,
    pub on_surface: Hsla,
    pub muted: Hsla,
    pub border: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub on_accent: Hsla,
    pub accent_subtle: Hsla,
    pub danger: Hsla,
    pub danger_subtle: Hsla,
    pub hover: Hsla,
    /// A program that answers: the one colour of things going as they should.
    pub ok: Hsla,
}

impl Theme {
    #[must_use]
    pub fn sumi() -> Self {
        Self {
            dark: true,
            surface: rgb(0x0019_1919).into(),
            surface_raised: rgb(0x0023_2323).into(),
            on_surface: rgb(0x00e6_e6e6).into(),
            muted: rgb(0x009a_9a9a).into(),
            border: rgb(0x0033_3333).into(),
            accent: rgb(0x00e0_a800).into(),
            accent_hover: rgb(0x00c9_9700).into(),
            on_accent: rgb(0x0019_1919).into(),
            accent_subtle: rgba(0xe0a8_0026).into(),
            danger: rgb(0x00ff_6b6b).into(),
            danger_subtle: rgb(0x003a_1a1a).into(),
            hover: rgb(0x0033_3333).into(),
            ok: rgb(0x004d_d6a1).into(),
        }
    }

    #[must_use]
    pub fn kinari() -> Self {
        Self {
            dark: false,
            surface: rgb(0x00fa_f6ef).into(),
            surface_raised: rgb(0x00ff_fdf8).into(),
            on_surface: rgb(0x003a_2f28).into(),
            muted: rgb(0x006f_6257).into(),
            border: rgb(0x00e3_d9c9).into(),
            accent: rgb(0x009a_6a00).into(),
            accent_hover: rgb(0x0082_5900).into(),
            on_accent: rgb(0x00ff_fdf8).into(),
            accent_subtle: rgba(0x9a6a_001a).into(),
            danger: rgb(0x009c_2b1d).into(),
            danger_subtle: rgb(0x00f9_e9e4).into(),
            hover: rgba(0x9a6a_001a).into(),
            ok: rgb(0x002a_9d6e).into(),
        }
    }

    /// The theme chosen, the system's for 自動.
    #[must_use]
    pub fn chosen(choice: ThemeChoice, appearance: WindowAppearance) -> Self {
        match choice {
            ThemeChoice::Light => Self::kinari(),
            ThemeChoice::Dark => Self::sumi(),
            ThemeChoice::Auto => match appearance {
                WindowAppearance::Light | WindowAppearance::VibrantLight => Self::kinari(),
                WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::sumi(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_follows_the_system_and_the_others_do_not() {
        for appearance in [WindowAppearance::Light, WindowAppearance::VibrantLight] {
            assert_eq!(
                Theme::chosen(ThemeChoice::Auto, appearance),
                Theme::kinari()
            );
            assert_eq!(Theme::chosen(ThemeChoice::Dark, appearance), Theme::sumi());
        }
        for appearance in [WindowAppearance::Dark, WindowAppearance::VibrantDark] {
            assert_eq!(Theme::chosen(ThemeChoice::Auto, appearance), Theme::sumi());
            assert_eq!(
                Theme::chosen(ThemeChoice::Light, appearance),
                Theme::kinari()
            );
        }
    }
}
