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

//! The debug UI's look, its theme: its scale, sizes, colors and the case
//! of its labels; and the styles of its text, each drawn in a font of its
//! own if it is given one.

use nadir_core::{Color, Vec2};
use nadir_render::UiScale;

/// The debug UI's look, its theme: tokens for its sizes, colors and
/// motifs, each widget's states among them. Sizes are in UI units: a UI
/// unit is a pixel of the font.
///
/// The default is the engine's own look, which the debug windows of a
/// development build have. The tokens past [`Style::selection`] are
/// another look's: a line, a bracket or a focus ring that is transparent,
/// or 0 long, is not drawn, so the default draws none of them, and its
/// extra colors are those of its widgets. A tool sets its own theme with
/// [`DebugUi::style_mut`](crate::DebugUi::style_mut), and its fonts with
/// [`DebugUi::set_text_font`](crate::DebugUi::set_text_font): the studio's
/// follows Cargobay's (roadmap M12.1, ADR-0097).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// The UI's scale: the settings' UI scale, a free one, by default the
    /// output's own pixels (`UiScale::Free(1.0)`).
    pub scale: UiScale,
    /// Around a row's text, above and below, and inside a window's edges.
    pub padding: f32,
    /// Between two rows, or two widgets of a row.
    pub spacing: f32,
    /// How far a tree node's children are moved in.
    pub indent: f32,
    /// How much of a row a control takes, its label after it.
    pub control_share: f32,
    /// How wide a labeled control is in a row of several
    /// ([`Ui::horizontal`](crate::Ui::horizontal)).
    pub control_width: f32,
    /// How wide the scrollbar is, and how large the resize grip.
    pub scrollbar: f32,
    /// How far a button's, a tab's and a tooltip's text is from their
    /// sides.
    pub inset: f32,
    /// The smallest a window may be made.
    pub min_size: Vec2,
    /// A window's body.
    pub panel: Color,
    /// A window's title bar.
    pub title: Color,
    /// The title bar of the window in front.
    pub title_front: Color,
    /// A control at rest.
    pub widget: Color,
    /// A control under the pointer.
    pub hot: Color,
    /// A control held.
    pub active: Color,
    /// A checkbox's mark, a slider's handle, a plot's line.
    pub accent: Color,
    /// Text.
    pub text: Color,
    /// A line, the scrollbar's track.
    pub dim: Color,
    /// Selected text.
    pub selection: Color,
    /// Text of less weight: a tab not selected, an icon at rest.
    pub text_secondary: Color,
    /// Muted text: an eyebrow, a hint.
    pub text_muted: Color,
    /// Text and icons under the pointer, a match in the command palette.
    pub text_hot: Color,
    /// A hairline: a window's, an area's or a popup's border, a splitter's
    /// rule, the line under a tab strip.
    pub line: Color,
    /// A stronger line: a button's border.
    pub line_strong: Color,
    /// A row, a tab or an icon under the pointer: its wash.
    pub row_hover: Color,
    /// The row picked: the palette's, and a splitter under the pointer.
    pub row_selected: Color,
    /// The fill of what shows over the rest: a tooltip and the palette.
    pub popup: Color,
    /// The shade over the screen under the palette.
    pub shade: Color,
    /// What is ready or done: a status dot.
    pub ok: Color,
    /// What is busy or needs a look: a status dot.
    pub busy: Color,
    /// What failed: a status dot, an error.
    pub error: Color,
    /// How long a bracket corner's arms are, in the accent's color, at the
    /// top-left and bottom-right corners of the palette and of a button,
    /// whose brackets are half as long until the pointer is over it. 0
    /// draws none.
    pub bracket: f32,
    /// How wide a section title's rule is, in the accent's color, at its
    /// left.
    pub rule: f32,
    /// How thick the border of a text field with the keyboard is, inside
    /// its edges, in the accent's color. 0 draws none. A field's text sits
    /// this much further in from its sides, focused or not.
    pub focus_ring: f32,
    /// The case of a label: a window's title, a button's, a tab's, a
    /// section title and an eyebrow.
    pub label_case: LabelCase,
}

/// How a label's text is shown.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LabelCase {
    /// As the code wrote it.
    #[default]
    AsWritten,
    /// In capitals: the ASCII letters raised, the others as written. A
    /// widget's identity is still its text as written.
    Upper,
}

/// What a text is, which says the font it is drawn in: each style without
/// a font of its own ([`DebugUi::set_text_font`](crate::DebugUi::set_text_font))
/// is drawn in the body's, the font the debug UI was made with.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextStyle {
    /// A label, a list's row, a field's text, a tooltip.
    #[default]
    Body,
    /// A window's title, a button's, a tab's, a section title.
    Label,
    /// The small label over a group.
    Eyebrow,
    /// Paths, numbers and logs, in a font of one width.
    Mono,
}

impl TextStyle {
    /// Every style, in order.
    pub const ALL: [TextStyle; 4] = [
        TextStyle::Body,
        TextStyle::Label,
        TextStyle::Eyebrow,
        TextStyle::Mono,
    ];

    /// Its place among the fonts a debug UI keeps, the body's first.
    pub(crate) fn index(self) -> usize {
        match self {
            TextStyle::Body => 0,
            TextStyle::Label => 1,
            TextStyle::Eyebrow => 2,
            TextStyle::Mono => 3,
        }
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            scale: UiScale::Free(1.0),
            padding: 2.0,
            spacing: 2.0,
            indent: 10.0,
            control_share: 0.6,
            control_width: 80.0,
            scrollbar: 6.0,
            inset: 4.0,
            min_size: Vec2::new(60.0, 40.0),
            panel: Color::rgba(24, 24, 32, 230),
            title: Color::rgb(48, 48, 72),
            title_front: Color::rgb(64, 72, 128),
            widget: Color::rgb(56, 56, 72),
            hot: Color::rgb(80, 80, 104),
            active: Color::rgb(104, 104, 144),
            accent: Color::rgb(160, 200, 255),
            text: Color::rgb(230, 230, 230),
            dim: Color::rgb(96, 96, 112),
            selection: Color::rgb(64, 96, 160),
            text_secondary: Color::rgb(230, 230, 230),
            text_muted: Color::rgb(150, 150, 170),
            text_hot: Color::rgb(230, 230, 230),
            line: Color::TRANSPARENT,
            line_strong: Color::TRANSPARENT,
            row_hover: Color::rgb(80, 80, 104),
            row_selected: Color::rgb(64, 96, 160),
            popup: Color::rgb(24, 24, 32),
            shade: Color::rgba(0, 0, 0, 96),
            ok: Color::rgb(96, 200, 120),
            busy: Color::rgb(230, 190, 60),
            error: Color::rgb(230, 96, 96),
            bracket: 0.0,
            rule: 3.0,
            focus_ring: 0.0,
            label_case: LabelCase::AsWritten,
        }
    }
}
