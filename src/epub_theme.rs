//! Colour palettes for the EPUB reader (配色), independent of the app theme.

use crate::settings::Preferences;
use gpui::{rgb, Hsla};

#[derive(Clone, Copy)]
pub(crate) struct ReaderColors {
    pub bg: Hsla,
    pub text: Hsla,
    pub heading: Hsla,
    pub muted: Hsla,
    pub line: Hsla,
    pub code_bg: Hsla,
    pub sidebar: Hsla,
    pub hover: Hsla,
    pub active_bg: Hsla,
    pub accent: Hsla,
}

/// The reader palette choices shown in the header and the Aa panel:
/// (preference value, swatch colour, 中文 name, English name).
pub(crate) const THEMES: [(&str, u32, &str, &str); 5] = [
    ("", 0xffffff, "白色", "White"),
    ("cream", 0xf5ecd8, "米黄", "Cream"),
    ("green", 0xdcebd8, "护眼", "Green"),
    ("gray", 0xe3e5e8, "浅灰", "Gray"),
    ("dark", 0x2c2d30, "深色", "Dark"),
];

fn hx(hex: u32) -> Hsla { rgb(hex).into() }

pub(crate) fn colors(prefs: &Preferences) -> ReaderColors {
    match prefs.epub_theme.as_str() {
        "cream" => ReaderColors {
            bg: hx(0xf8f1e2),
            text: hx(0x3c3427),
            heading: hx(0x2b251b),
            muted: hx(0x978a73),
            line: hx(0xe6dbc5),
            code_bg: hx(0xf0e7d3),
            sidebar: hx(0xf3ebd9),
            hover: hx(0xeae0ca),
            active_bg: hx(0xf0dfb8),
            accent: hx(0x2f80ed),
        },
        "green" => ReaderColors {
            bg: hx(0xe8f1e4),
            text: hx(0x2f3b2f),
            heading: hx(0x223022),
            muted: hx(0x7d8c7d),
            line: hx(0xd3e0cf),
            code_bg: hx(0xdfeade),
            sidebar: hx(0xedf4ea),
            hover: hx(0xdde8da),
            active_bg: hx(0xd2e5f8),
            accent: hx(0x2f80ed),
        },
        "gray" => ReaderColors {
            bg: hx(0xedeff2),
            text: hx(0x303338),
            heading: hx(0x1f2227),
            muted: hx(0x828892),
            line: hx(0xd8dce2),
            code_bg: hx(0xe4e7ec),
            sidebar: hx(0xe7eaee),
            hover: hx(0xe1e4e9),
            active_bg: hx(0xdbe9fc),
            accent: hx(0x2f80ed),
        },
        "dark" => ReaderColors {
            bg: hx(0x1b1c1f),
            text: hx(0xc8ccd2),
            heading: hx(0xeceef1),
            muted: hx(0x858b94),
            line: hx(0x303338),
            code_bg: hx(0x25272b),
            sidebar: hx(0x202226),
            hover: hx(0x2b2e33),
            active_bg: hx(0x1e3a5f),
            accent: hx(0x6ea8ff),
        },
        _ => ReaderColors {
            bg: hx(0xffffff),
            text: hx(0x303236),
            heading: hx(0x1f2329),
            muted: hx(0x8b9099),
            line: hx(0xe5e7eb),
            code_bg: hx(0xf6f7f9),
            sidebar: hx(0xf6f7f9),
            hover: hx(0xeef0f3),
            active_bg: hx(0xe8f2ff),
            accent: hx(0x2f80ed),
        },
    }
}
