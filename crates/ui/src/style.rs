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

//! How the widgets look: their font, colors and sizes, and the nine-slice
//! frames of panels and buttons.

use nadir_core::{Color, Handle, Rect, Vec2};
use nadir_render::{Font, Texture, UiScale};

use crate::layout::Insets;

/// A frame drawn from a region of a texture in nine pieces: its four
/// corners as they are, its edges stretched along, and its middle
/// stretched both ways, so that one small image frames a panel of any
/// size.
///
/// Each texel of the region is one UI unit. Where a rect is smaller than
/// the corners, both corners of that axis shrink by the same share to fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSlice {
    /// The texture, usually an atlas page.
    pub texture: Handle<Texture>,
    /// The region of the texture, normalized: (0, 0) to (1, 1) is all of
    /// it.
    pub uv: Rect,
    /// The region's size in texels.
    pub size: Vec2,
    /// How many texels of the region each corner and edge keeps, from each
    /// side.
    pub border: Insets,
}

impl NineSlice {
    /// The nine pieces of the frame drawn over `rect`: each one's rect in
    /// UI units, and its region of the texture, normalized; row by row from
    /// the top-left corner: the top-left corner, the top edge, the top-right
    /// corner, then the left edge, the middle and the right edge, then the
    /// bottom row. A piece with no area is still listed. A negative border
    /// is 0.
    ///
    /// ```
    /// use std::num::NonZeroU32;
    ///
    /// use nadir_core::{GenIndex, Handle, Rect, Vec2};
    /// use nadir_ui::{Insets, NineSlice};
    ///
    /// // A 16 × 16 frame whose corners are 4 texels, over a 40 × 20 rect.
    /// let frame = NineSlice {
    ///     texture: Handle::new(GenIndex::new(0, NonZeroU32::MIN)),
    ///     uv: Rect::new(Vec2::ZERO, Vec2::ONE),
    ///     size: Vec2::splat(16.0),
    ///     border: Insets::all(4.0),
    /// };
    /// let pieces = frame.pieces(Rect::new(Vec2::ZERO, Vec2::new(40.0, 20.0)));
    /// // The top edge: stretched from 4 to 36, its texels from 1/4 to 3/4.
    /// assert_eq!(pieces[1].0, Rect::new(Vec2::new(4.0, 0.0), Vec2::new(36.0, 4.0)));
    /// assert_eq!(pieces[1].1, Rect::new(Vec2::new(0.25, 0.0), Vec2::new(0.75, 0.25)));
    /// ```
    pub fn pieces(&self, rect: Rect) -> [(Rect, Rect); 9] {
        // One axis's four edges, on screen and in the texture.
        let axis = |min: f32, max: f32, before: f32, after: f32, uv: (f32, f32), size: f32| {
            let (before, after) = (before.max(0.0), after.max(0.0));
            let span = (max - min).max(0.0);
            let share = if before + after > span && before + after > 0.0 {
                span / (before + after)
            } else {
                1.0
            };
            let screen = [min, min + before * share, max - after * share, max];
            let (low, high) = uv;
            let per_texel = if size > 0.0 { (high - low) / size } else { 0.0 };
            let texture = [
                low,
                low + before * per_texel,
                high - after * per_texel,
                high,
            ];
            (screen, texture)
        };
        let (xs, us) = axis(
            rect.min.x,
            rect.max.x,
            self.border.left,
            self.border.right,
            (self.uv.min.x, self.uv.max.x),
            self.size.x,
        );
        let (ys, vs) = axis(
            rect.min.y,
            rect.max.y,
            self.border.top,
            self.border.bottom,
            (self.uv.min.y, self.uv.max.y),
            self.size.y,
        );
        std::array::from_fn(|piece| {
            let (column, row) = (piece % 3, piece / 3);
            let screen = Rect::new(
                Vec2::new(xs[column], ys[row]),
                Vec2::new(xs[column + 1], ys[row + 1]),
            );
            let texture = Rect::new(
                Vec2::new(us[column], vs[row]),
                Vec2::new(us[column + 1], vs[row + 1]),
            );
            (screen, texture)
        })
    }
}

/// The colors the widgets are drawn in, sRGB.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiColors {
    /// A panel's box, or the tint of its frame.
    pub panel: Color,
    /// A button's box, a toggle's, a slider's, a list row's and a tab's.
    pub widget: Color,
    /// The box of the widget that has the focus.
    pub focus: Color,
    /// The box of a widget the click holds down.
    pub pressed: Color,
    /// A selected list row's box, and the selected tab's.
    pub selected: Color,
    /// A toggle that is on, a slider's and a bar's fill, a text field's
    /// caret, and a scroll bar's thumb.
    pub accent: Color,
    /// Text.
    pub text: Color,
    /// A title: the menu kit's. No widget here draws one.
    pub title: Color,
    /// Text that matters less: the menu kit's lines of text, and a toggle
    /// of its that is off. No widget here draws any.
    pub dim: Color,
    /// A slider's and a bar's track, a toggle's box, a text field's inside,
    /// and a scroll bar's track.
    pub track: Color,
    /// The shade over the rest of the UI behind a modal window, and the menu
    /// kit's backdrop.
    pub shade: Color,
    /// The box of a slot that would take what is carried, under the pointer
    /// or the focus.
    pub accepts: Color,
    /// The box of a slot that would refuse what is carried, under the
    /// pointer or the focus.
    pub refuses: Color,
}

impl Default for UiColors {
    /// The menu kit's look: light text on dark blue boxes, the focus
    /// brighter, and a gold accent; a slot that would take what is carried
    /// green, and one that would refuse it red, and behind a modal window
    /// the menu kit's backdrop, which darkens what is there.
    fn default() -> Self {
        Self {
            panel: Color::rgba(14, 18, 30, 232),
            widget: Color::rgb(36, 44, 68),
            focus: Color::rgb(64, 88, 148),
            pressed: Color::rgb(24, 30, 48),
            selected: Color::rgb(96, 80, 40),
            accent: Color::rgb(240, 200, 80),
            text: Color::rgb(240, 240, 240),
            title: Color::rgb(255, 222, 124),
            dim: Color::rgb(156, 164, 182),
            track: Color::rgb(14, 18, 30),
            shade: Color::rgba(0, 0, 0, 144),
            accepts: Color::rgb(48, 112, 64),
            refuses: Color::rgb(120, 40, 40),
        }
    }
}

/// How the widgets are drawn and sized. The sizes are in UI units of
/// [`UiStyle::scale`], which for pixel UI are the virtual image's pixels.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiStyle {
    /// The font of every text, whose UI unit is a pixel of the font: the
    /// one the [`TextMeasure`](crate::TextMeasure) measures.
    pub font: Handle<Font>,
    /// A texture with a white region, which every box is drawn of, tinted.
    pub white: Handle<Texture>,
    /// The white region of [`UiStyle::white`], normalized. Keep it inside
    /// the white texels, off their edge, so that a box drawn large samples
    /// no neighbor.
    pub white_uv: Rect,
    /// The UI's scale: [`UiScale::Pixel(1)`](UiScale::Pixel) by default.
    pub scale: UiScale,
    /// The frame of a panel, or `None` for a box of
    /// [`UiColors::panel`].
    pub panel: Option<NineSlice>,
    /// The frame of a button, tinted by its state's color, or `None` for a
    /// box.
    pub button: Option<NineSlice>,
    /// The space round a widget's text, inside its box.
    pub padding: f32,
    /// The space between two tabs.
    pub gap: f32,
    /// The height of a button, a toggle, a slider, a text field, a list row
    /// and a tab.
    pub row: f32,
    /// A slider's track's width.
    pub slider: f32,
    /// A slider's track's height.
    pub track: f32,
    /// A scroll bar's width.
    pub scroll_bar: f32,
    /// How far a line of the wheel scrolls.
    pub wheel: f32,
    /// The colors.
    pub colors: UiColors,
}

impl UiStyle {
    /// Pixel UI at one unit a virtual pixel, with boxes for frames: rows 14
    /// high with 3 of padding, tabs 2 apart, sliders 80 wide, tracks 4
    /// high, scroll bars 4 wide, the wheel scrolling a row a line, in
    /// [`UiColors::default`].
    pub fn new(font: Handle<Font>, white: Handle<Texture>, white_uv: Rect) -> Self {
        Self {
            font,
            white,
            white_uv,
            scale: UiScale::Pixel(1),
            panel: None,
            button: None,
            padding: 3.0,
            gap: 2.0,
            row: 14.0,
            slider: 80.0,
            track: 4.0,
            scroll_bar: 4.0,
            wheel: 14.0,
            colors: UiColors::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use nadir_core::GenIndex;

    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1))
    }

    /// A frame of the region (0.5, 0) to (1, 0.5) of a texture, 16 texels
    /// square, its left and top kept 4 texels, its right 2 and its bottom 6.
    fn frame() -> NineSlice {
        NineSlice {
            texture: Handle::new(GenIndex::new(3, NonZeroU32::MIN)),
            uv: rect(0.5, 0.0, 1.0, 0.5),
            size: Vec2::splat(16.0),
            border: Insets {
                left: 4.0,
                top: 4.0,
                right: 2.0,
                bottom: 6.0,
            },
        }
    }

    #[test]
    fn the_corners_keep_their_texels_and_the_rest_stretches() {
        let pieces = frame().pieces(rect(10.0, 20.0, 50.0, 60.0));
        // Texels 4, 2 and 6 of 16 in a region half the texture wide.
        let (u, v) = ([0.5, 0.625, 0.9375, 1.0], [0.0, 0.125, 0.3125, 0.5]);
        let (x, y) = ([10.0, 14.0, 48.0, 50.0], [20.0, 24.0, 54.0, 60.0]);
        for (piece, (screen, texture)) in pieces.into_iter().enumerate() {
            let (column, row) = (piece % 3, piece / 3);
            assert_eq!(
                screen,
                rect(x[column], y[row], x[column + 1], y[row + 1]),
                "piece {piece}"
            );
            assert_eq!(
                texture,
                rect(u[column], v[row], u[column + 1], v[row + 1]),
                "piece {piece}"
            );
        }
    }

    #[test]
    fn corners_wider_than_the_rect_shrink_by_one_share() {
        // 3 wide for corners of 4 and 2: each three sixths; 20 high fits.
        let pieces = frame().pieces(rect(0.0, 0.0, 3.0, 20.0));
        assert_eq!(pieces[0].0, rect(0.0, 0.0, 2.0, 4.0));
        assert_eq!(pieces[1].0, rect(2.0, 0.0, 2.0, 4.0), "no middle left");
        assert_eq!(pieces[2].0, rect(2.0, 0.0, 3.0, 4.0));
        // The texture's regions do not shrink.
        assert_eq!(pieces[0].1, rect(0.5, 0.0, 0.625, 0.125));
        // A rect of no size: every piece at its corner.
        let none = frame().pieces(rect(5.0, 5.0, 5.0, 5.0));
        assert!(
            none.iter()
                .all(|(screen, _)| *screen == rect(5.0, 5.0, 5.0, 5.0))
        );
    }

    #[test]
    fn a_negative_border_is_0_and_a_region_of_no_texels_has_no_border_in_it() {
        let mut frame = frame();
        frame.border = Insets::all(-3.0);
        let pieces = frame.pieces(rect(0.0, 0.0, 8.0, 8.0));
        assert_eq!(pieces[4].0, rect(0.0, 0.0, 8.0, 8.0), "the middle is all");
        let mut frame = self::frame();
        frame.size = Vec2::ZERO;
        let pieces = frame.pieces(rect(0.0, 0.0, 40.0, 40.0));
        assert_eq!(pieces[4].1, rect(0.5, 0.0, 1.0, 0.5));
    }
}
