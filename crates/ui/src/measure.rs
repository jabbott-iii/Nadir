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

//! How the widgets measure their text: a trait, so that the toolkit's
//! tests can measure without a font file, and its implementation for a
//! bitmap [`Font`].

use nadir_core::Vec2;
use nadir_render::{Font, PlacedGlyph, TextLayout};

/// A character of a text, laid out by a [`TextMeasure`]: enough to place a
/// caret before it, or an icon on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphAt {
    /// Where it starts in the text, in bytes.
    pub byte: usize,
    /// The pen before it, in UI units from the block's left edge: its line's
    /// alignment included.
    pub x: f32,
    /// How far it moves the pen.
    pub advance: f32,
    /// Its line, from 0 at the top.
    pub line: u32,
}

/// What the widgets know of their text: its size, and where each character
/// goes, in UI units, as the font that draws it lays it out
/// (`nadir_render::Font::layout`, whose rules for wrapping, markup and
/// spaces a measure keeps). [`FontMeasure`] measures with a bitmap
/// [`Font`], a UI unit a pixel of the font.
pub trait TextMeasure {
    /// The height of a line.
    fn line_height(&self) -> f32;

    /// The size of `text`'s block, laid out as `layout` says: as wide as
    /// its widest line, or `layout.max_width` if that is wider, and a line
    /// height a line.
    fn measure(&self, text: &str, layout: &TextLayout) -> Vec2;

    /// Lays `text` out as `layout` says, appending each character drawn,
    /// spaces too, in order, to `out`, and returns its block's size, as
    /// [`TextMeasure::measure`] does.
    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2;
}

/// A [`TextMeasure`] of a bitmap [`Font`]: a copy of the font the UI draws
/// with ([`UiStyle::font`](crate::UiStyle::font)), so that a pass borrows no
/// asset.
///
/// It keeps a list of the last text's glyphs, so that a text laid out no
/// longer than one before allocates nothing.
#[derive(Clone, Debug)]
pub struct FontMeasure {
    font: Font,
    placed: Vec<PlacedGlyph>,
}

impl FontMeasure {
    /// The measures of `font`.
    pub fn new(font: Font) -> Self {
        Self {
            font,
            placed: Vec::new(),
        }
    }

    /// The font.
    pub fn font(&self) -> &Font {
        &self.font
    }
}

impl TextMeasure for FontMeasure {
    fn line_height(&self) -> f32 {
        self.font.line_height() as f32
    }

    fn measure(&self, text: &str, layout: &TextLayout) -> Vec2 {
        self.font.measure(text, layout).as_vec2()
    }

    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
        self.placed.clear();
        let size = self.font.layout(text, layout, &mut self.placed);
        out.extend(self.placed.iter().map(|placed| GlyphAt {
            byte: placed.byte,
            // A glyph's rectangle is at the pen plus its offset.
            x: (placed.position.x - placed.glyph.offset().x) as f32,
            advance: placed.glyph.advance() as f32,
            line: placed.line,
        }));
        size.as_vec2()
    }
}
