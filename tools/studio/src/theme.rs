// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! The studio's look: Cargobay's dark theme, `cargobay-dark`, as
//! nadir-debug's theme tokens (ADR-0097), and the files of its fonts.
//!
//! Cargobay draws its panels translucent over a backdrop; the studio has
//! none yet, so it takes the theme's solid values, each translucent token
//! composited over the background, where the theme gives one.

use nadir::render::UiScale;
use nadir_core::{Color, Vec2};
use nadir_debug::{LabelCase, Style, TextStyle};

/// The window's background, `bg`.
pub(crate) const BG: Color = Color::rgb(0x0b, 0x0c, 0x0d);
/// Raised surfaces, the title strip and the activity bar: `bg-raise`.
pub(crate) const RAISED: Color = Color::rgb(0x12, 0x15, 0x17);
/// The side and bottom panels: `panel`, solid.
pub(crate) const PANEL: Color = Color::rgb(0x0f, 0x11, 0x13);
/// The status bar: `bar`, solid.
pub(crate) const BAR: Color = Color::rgb(0x19, 0x1e, 0x20);
/// The accent's wash, under the title strip's rule: `teal-wash`.
pub(crate) const TEAL_WASH: Color = Color::rgba(92, 203, 203, 26);

/// The colors the level editor draws an IntGrid's values in, the first for
/// 1, and its entities in, by their definition: the theme's accent, `ok`,
/// `busy` and `error`, then a violet and a blue, which LDtk's own colors,
/// not read, would replace.
pub(crate) const VALUES: [Color; 6] = [
    Color::rgb(0x5c, 0xcb, 0xcb),
    Color::rgb(0x3d, 0xdc, 0x97),
    Color::rgb(0xf2, 0xc2, 0x00),
    Color::rgb(0xff, 0x8a, 0x80),
    Color::rgb(0xa9, 0x8b, 0xfa),
    Color::rgb(0x6c, 0xa8, 0xff),
];

/// The fonts of the text styles, cooked from `tools/studio/assets/fonts`
/// (`make_fonts.py`): Saira at 13 px for the body, Saira SemiBold at 12 px
/// for labels and 11 px for eyebrows, and JetBrains Mono at 12 px.
pub(crate) const FONTS: [(TextStyle, &str); 4] = [
    (TextStyle::Body, "atlas/fonts/body.font.kbj"),
    (TextStyle::Label, "atlas/fonts/label.font.kbj"),
    (TextStyle::Eyebrow, "atlas/fonts/eyebrow.font.kbj"),
    (TextStyle::Mono, "atlas/fonts/mono.font.kbj"),
];
/// The atlas the fonts' glyphs are in, with the white image the UI's boxes
/// are drawn of.
pub(crate) const ATLAS: &str = "atlas/fonts.kbj";
pub(crate) const WHITE: &str = "fonts/white";

/// nadir-debug's theme in Cargobay's values, at `scale` output pixels a
/// unit.
pub(crate) fn style(scale: f32) -> Style {
    let mut style = Style::default();
    style.scale = UiScale::Free(scale);
    // The body's 13 px at a line of 20, and 2 above and below: rows 24
    // high, as Cargobay's small buttons and status bar are.
    style.padding = 2.0;
    style.spacing = 6.0;
    style.indent = 12.0;
    style.inset = 12.0;
    style.control_width = 160.0;
    style.scrollbar = 8.0;
    style.min_size = Vec2::new(200.0, 120.0);
    style.panel = PANEL;
    style.title = Color::rgb(0x1b, 0x23, 0x26);
    style.title_front = Color::rgb(0x29, 0x35, 0x3a);
    // A tile: `ghost` at rest, `teal-wash` under the pointer, `teal-fill`
    // held.
    style.widget = Color::rgb(0x12, 0x13, 0x14);
    style.hot = Color::rgb(0x13, 0x1f, 0x20);
    style.active = Color::rgb(0x1b, 0x32, 0x33);
    style.accent = Color::rgb(0x5c, 0xcb, 0xcb);
    style.text = Color::rgb(0xee, 0xf2, 0xf3);
    style.dim = Color::rgb(0x34, 0x44, 0x4a);
    style.selection = Color::rgb(0x27, 0x51, 0x52);
    style.text_secondary = Color::rgb(0xb3, 0xbd, 0xc1);
    style.text_muted = Color::rgb(0x7d, 0x89, 0x8e);
    style.text_hot = Color::rgb(0x8f, 0xe5, 0xe5);
    // White at 8% and 16%, over whatever they cross.
    style.line = Color::rgba(255, 255, 255, 20);
    style.line_strong = Color::rgba(255, 255, 255, 41);
    style.row_hover = Color::rgba(255, 255, 255, 6);
    // `teal-glow`, at 35%.
    style.row_selected = Color::rgba(92, 203, 203, 89);
    style.popup = Color::rgb(0x14, 0x18, 0x1a);
    style.shade = Color::rgba(0, 0, 0, 102);
    style.ok = Color::rgb(0x3d, 0xdc, 0x97);
    style.busy = Color::rgb(0xf2, 0xc2, 0x00);
    style.error = Color::rgb(0xff, 0x8a, 0x80);
    style.bracket = 12.0;
    style.rule = 3.0;
    style.focus_ring = 2.0;
    style.label_case = LabelCase::Upper;
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theme_takes_cargobay_s_values_and_leaves_the_default_alone() {
        let style = style(1.5);
        assert_eq!(style.scale, UiScale::Free(1.5));
        assert_eq!(style.accent, Color::rgb(92, 203, 203));
        assert_eq!(style.text, Color::rgb(238, 242, 243));
        assert_eq!(style.label_case, LabelCase::Upper);
        assert_eq!(style.bracket, 12.0);
        // The engine's own look is untouched.
        assert_eq!(Style::default().label_case, LabelCase::AsWritten);
        assert_eq!(Style::default().bracket, 0.0);
    }

    #[test]
    fn every_text_style_has_a_font() {
        for style in TextStyle::ALL {
            assert_eq!(FONTS.iter().filter(|(of, _)| *of == style).count(), 1);
        }
    }
}
