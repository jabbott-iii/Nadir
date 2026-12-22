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

//! What the game asks the renderer to draw in a frame.

use std::fmt::{self, Write};
use std::ops::Range;
use std::time::Duration;

use nadir_assets::Handle;
use nadir_core::{Color, Rect, UVec2, Vec2};

use crate::view::View;
use crate::{
    Font, ParticleList, StripList, TextLayout, Texture, TileLayerDraw, UiList, WorldCulling,
    WorldViews,
};

/// How far past the edges of the view, in virtual pixels, a sprite or a
/// glyph is still drawn ([`Camera2D::cull_rect`]).
const CULL_MARGIN: f32 = 0.5;

/// The view of the world: what is at the center of the screen, and how
/// large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    /// The world point at the center of the view.
    pub position: Vec2,
    /// Virtual pixels per world unit. Pixel-perfect rendering rounds it to
    /// a whole number, at least 1.
    pub zoom: f32,
    /// An offset added to the position, for screen shake.
    pub shake: Vec2,
}

impl Camera2D {
    /// The part of the world worth drawing in a virtual image
    /// `virtual_size` large, for culling: skipping what the view misses
    /// before it is sorted and drawn. It is the view the renderer draws,
    /// centered on the position moved by the shake, at the zoom rounded to
    /// a whole number as pixel-perfect rendering rounds it, with its
    /// top-left corner on a whole virtual pixel; grown by half a virtual
    /// pixel on every side.
    ///
    /// A sprite whose [`SpriteDraw::bounds`] do not overlap it, by
    /// [`Rect::intersects`], draws no pixel, and neither does a glyph whose
    /// quad does not. The facade's `nadir::extract_sprites` skips such
    /// sprites, and [`Renderer::render`](crate::Renderer::render) such
    /// glyphs of the world's texts, counting them in
    /// [`FrameStats::culled_glyphs`](crate::FrameStats::culled_glyphs). A
    /// game that pushes its own sprites can skip them the same way, with
    /// [`RenderFrame::culling`] when the frame has world views, which may
    /// see what the camera does not.
    ///
    /// The half pixel is room for rounding: a turned quad's corners on the
    /// GPU, whose sine and cosine differ a little from the processor's,
    /// and an unturned quad's corner, which the renderer moves to the
    /// nearest whole virtual pixel. That move takes a quad that only
    /// touches the view at most half a pixel into it, short of the centers
    /// of the pixels at its edge, so the quad still draws nothing there.
    /// A sprite one virtual pixel or more outside the view is culled.
    pub fn cull_rect(&self, virtual_size: UVec2) -> Rect {
        let view = View::new(self, virtual_size);
        let shown = view.world_rect();
        let margin = Vec2::splat(CULL_MARGIN / view.zoom());
        Rect::new(shown.min - margin, shown.max + margin)
    }
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            position: Vec2::ZERO,
            zoom: 1.0,
            shake: Vec2::ZERO,
        }
    }
}

/// How a sprite is ordered among the others of its layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SortMode {
    /// By its pivot's y: lower on screen is drawn later, in front.
    #[default]
    YSort,
    /// At a fixed depth, for ground decals and the like. `Fixed(0)` is
    /// behind every y-sorted sprite of its layer, and `Fixed(u32::MAX)` in
    /// front of every one.
    Fixed(u32),
}

/// Which way a sprite or a tile is mirrored: a sprite about its pivot
/// ([`SpriteDraw::flip`]), a tile in its cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Flip {
    /// Left to right.
    pub x: bool,
    /// Top to bottom.
    pub y: bool,
}

/// How a sprite's, a text's or a UI quad's color meets what is drawn under
/// it. Each mode is blended in linear light, so light added sums as light
/// does (`docs/subsystems/render.md`, "Blend modes", ADR-0118).
///
/// Sprites are planned by layer and depth whatever their mode, and a batch
/// breaks where the mode changes, as it does where the texture does: put
/// effects in a layer of their own to keep the batches few.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpriteBlend {
    /// Painted over: the color, by its alpha, over what is there.
    #[default]
    Alpha,
    /// Light added: the color times its alpha added to what is there, for
    /// lasers, glows and explosions. A transparent texel adds nothing.
    Additive,
    /// Darkening: what is there times the color, for shadows. The color is
    /// mixed toward white by its alpha first, so a transparent texel leaves
    /// what is there as it is, and a half-transparent one darkens half as
    /// much.
    Multiply,
}

/// One sprite to draw in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteDraw {
    /// The texture, usually an atlas page.
    pub texture: Handle<Texture>,
    /// The region of the texture, normalized: (0, 0) to (1, 1) is all of
    /// it. A texture that failed to load shows all of its placeholder
    /// instead.
    pub uv: Rect,
    /// Where the pivot is in the world.
    pub position: Vec2,
    /// The size in world units.
    pub size: Vec2,
    /// The point of the sprite at `position`, normalized: (0.5, 1) is the
    /// middle of its bottom edge, its feet.
    pub pivot: Vec2,
    /// Radians, clockwise on screen, about the pivot.
    pub rotation: f32,
    /// A tint, sRGB, multiplied with the texture in linear light.
    pub color: Color,
    /// Higher layers are drawn in front of lower ones.
    pub layer: u8,
    /// How it is ordered within its layer.
    pub sort: SortMode,
    /// Which way it is mirrored, about its pivot, so that a trimmed frame
    /// mirrors as its untrimmed cell would: one whose pivot is in the middle
    /// of its width mirrors in place left to right, and one with its pivot
    /// at its feet hangs below them when mirrored top to bottom.
    pub flip: Flip,
    /// How its color meets what is under it.
    pub blend: SpriteBlend,
}

impl SpriteDraw {
    /// A sprite of all of `texture`, `size` large, with its feet at
    /// `position`: untinted, unrotated, y-sorted in layer 0, painted over
    /// with [`SpriteBlend::Alpha`].
    pub fn new(texture: Handle<Texture>, position: Vec2, size: Vec2) -> Self {
        Self {
            texture,
            uv: Rect::new(Vec2::ZERO, Vec2::ONE),
            position,
            size,
            pivot: Vec2::new(0.5, 1.0),
            rotation: 0.0,
            color: Color::WHITE,
            layer: 0,
            sort: SortMode::YSort,
            flip: Flip::default(),
            blend: SpriteBlend::Alpha,
        }
    }

    /// The box round its quad as it is drawn, in the world: `size` placed
    /// by the pivot, mirrored by the flip, and turned by `rotation` about
    /// the pivot, as the sprite shader turns it. A turned sprite's box is
    /// the smallest one, aligned with the axes, that holds its four
    /// corners. The renderer then moves an unturned sprite's corner to the
    /// nearest whole virtual pixel, which this box leaves out:
    /// [`Camera2D::cull_rect`] has room for it.
    pub fn bounds(&self) -> Rect {
        let mut pivot = self.pivot;
        if self.flip.x {
            pivot.x = 1.0 - pivot.x;
        }
        if self.flip.y {
            pivot.y = 1.0 - pivot.y;
        }
        if self.rotation == 0.0 {
            let corner = self.position - pivot * self.size;
            let far = corner + self.size;
            return Rect::new(corner.min(far), corner.max(far));
        }
        // The quad's center from the pivot, turned, and half its extent
        // along each axis once turned.
        let (sin, cos) = self.rotation.sin_cos();
        let center = (Vec2::splat(0.5) - pivot) * self.size;
        let center = Vec2::new(
            center.x * cos - center.y * sin,
            center.x * sin + center.y * cos,
        );
        let half = (self.size * 0.5).abs();
        let (sin, cos) = (sin.abs(), cos.abs());
        let half = Vec2::new(half.x * cos + half.y * sin, half.x * sin + half.y * cos);
        let center = self.position + center;
        Rect::new(center - half, center + half)
    }
}

/// How a text's glyphs are colored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlyphMode {
    /// The glyphs' alpha is a mask, in the text's color: the `text`
    /// program. A page's glyphs may then be any color: only their alpha is
    /// read.
    #[default]
    Mask,
    /// The glyphs' own colors times the text's color, as a sprite's: for a
    /// font whose pages hold colors, such as an outline darker than its
    /// glyphs (BMFont's `alphaChnl=2`).
    Rgba,
}

/// A text to draw in the world, in a [`Font`]: what [`TextList::push`]
/// takes with the text itself.
///
/// Its glyphs are drawn as sprites of its layer at its depth, unrotated,
/// each glyph's corner on a whole virtual pixel: grouped by page, and in
/// the order its characters are laid out on each, so that the glyphs of a
/// font of two pages that overlap may draw out of their order.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextDraw {
    /// The font.
    pub font: Handle<Font>,
    /// Where the pivot is in the world.
    pub position: Vec2,
    /// The point of the text's block at `position`, normalized over the
    /// block [`Font::measure`] gives: (0, 0) is its top-left corner, and
    /// (0.5, 1) the middle of its bottom edge. The block's corner is then
    /// moved by whole pixels, so that its glyphs stay on whole pixels.
    pub pivot: Vec2,
    /// How it is laid out: wrapping, alignment and markup.
    pub layout: TextLayout,
    /// Its color, sRGB, which tints the glyphs; a markup run's color takes
    /// its place, with its alpha times this one's.
    pub color: Color,
    /// Whether the glyphs are a mask in the color, or keep their own.
    pub glyphs: GlyphMode,
    /// Higher layers are drawn in front of lower ones.
    pub layer: u8,
    /// How it is ordered within its layer: [`SortMode::YSort`] by
    /// `position.y`, as a sprite by its pivot. At one depth, the sprites go
    /// first, then the texts in the order they were pushed. A shadow drawn
    /// under its text needs the same depth, pushed first: one pixel lower,
    /// a y-sorted shadow would be in front.
    pub sort: SortMode,
    /// How its glyphs' color meets what is under them, in either
    /// [`GlyphMode`].
    pub blend: SpriteBlend,
}

impl TextDraw {
    /// A text in `font` with its block's top-left corner at `position`:
    /// laid out with [`TextLayout::new`], white, its glyphs a mask, y-sorted
    /// in layer 0, painted over with [`SpriteBlend::Alpha`].
    pub fn new(font: Handle<Font>, position: Vec2) -> Self {
        Self {
            font,
            position,
            pivot: Vec2::ZERO,
            layout: TextLayout::new(),
            color: Color::WHITE,
            glyphs: GlyphMode::Mask,
            layer: 0,
            sort: SortMode::YSort,
            blend: SpriteBlend::Alpha,
        }
    }
}

/// The texts of a frame, each a [`TextDraw`] with its text, kept in one
/// buffer of characters, so that a frame that pushes the texts of the last
/// allocates nothing, formatted ones included ([`TextList::write`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextList {
    text: String,
    draws: Vec<(TextDraw, Range<usize>)>,
}

impl TextList {
    /// An empty list.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `text`, drawn as `draw` says.
    pub fn push(&mut self, draw: TextDraw, text: &str) {
        let start = self.text.len();
        self.text.push_str(text);
        self.draws.push((draw, start..self.text.len()));
    }

    /// Adds the text `args` formats, drawn as `draw` says, with no
    /// allocation once the list has held as much:
    /// `texts.write(draw, format_args!("Score {score}"))`. A text whose
    /// formatting fails is left out.
    pub fn write(&mut self, draw: TextDraw, args: fmt::Arguments<'_>) {
        let start = self.text.len();
        if self.text.write_fmt(args).is_err() {
            self.text.truncate(start);
            return;
        }
        self.draws.push((draw, start..self.text.len()));
    }

    /// The texts, in the order they were added.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&TextDraw, &str)> + '_ {
        self.draws
            .iter()
            .map(|(draw, range)| (draw, &self.text[range.clone()]))
    }

    /// The `index`th text, which must be one of the list's.
    pub(crate) fn at(&self, index: usize) -> (&TextDraw, &str) {
        let (draw, range) = &self.draws[index];
        (draw, &self.text[range.clone()])
    }

    /// How many texts there are.
    pub fn len(&self) -> usize {
        self.draws.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    /// Empties the list, keeping its capacity.
    pub fn clear(&mut self) {
        self.text.clear();
        self.draws.clear();
    }
}

/// Everything the renderer draws in a frame. Keep one and clear it each
/// frame, so that its lists keep their capacity.
///
/// It is `#[non_exhaustive]`, so that the fields that come with later tasks
/// break nothing: make it with [`RenderFrame::new`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct RenderFrame {
    /// The view of the world.
    pub camera: Camera2D,
    /// The background, and the color of the bars around an upscaled image.
    pub clear: Color,
    /// The sprites of the world, in any order.
    pub sprites: Vec<SpriteDraw>,
    /// The tile layers of the world, in any order: each in the
    /// [`TileLayers`](crate::TileLayers) the renderer is given.
    pub tile_layers: Vec<TileLayerDraw>,
    /// The texts of the world, in any order.
    pub texts: TextList,
    /// The particles of the world: each run drawn at its sort key among
    /// the sprites, texts and tile layers, in front of those of its layer
    /// and depth.
    pub particles: ParticleList,
    /// The strips of the world: lines and shapes, each drawn at its sort
    /// key, after the sprites, texts, tile layers and particles of its
    /// layer and depth, and moved as a whole onto the pixel grid.
    pub strips: StripList,
    /// More views of the world, four at most, each drawn into an image of
    /// its own if [`RenderFrame::ui`] shows it
    /// ([`UiList::view_image`]). Set them where the camera is set, before
    /// what the frame does not show is left out
    /// ([`RenderFrame::culling`]).
    pub views: WorldViews,
    /// The UI: sprites, texts, strips and the images of world views drawn
    /// on the output after the world is scaled up into it, each in its
    /// [`UiView`](crate::UiView)'s scale and clip, by layer and depth and
    /// then in the order they are pushed.
    pub ui: UiList,
    /// The time animated tiles show. The shader reads it in whole
    /// milliseconds, which wrap after 2^32 (49.7 days).
    pub time: Duration,
}

impl RenderFrame {
    /// An empty frame with a black background, at time 0.
    pub fn new() -> Self {
        Self {
            camera: Camera2D::default(),
            clear: Color::BLACK,
            sprites: Vec::new(),
            tile_layers: Vec::new(),
            texts: TextList::new(),
            particles: ParticleList::new(),
            strips: StripList::new(),
            views: WorldViews::new(),
            ui: UiList::new(),
            time: Duration::ZERO,
        }
    }

    /// Empties the lists for the next frame, keeping their capacity, takes
    /// the world views away, and puts the UI's view back to the default.
    /// The camera, the clear color and the time stay as they are.
    pub fn clear(&mut self) {
        self.sprites.clear();
        self.tile_layers.clear();
        self.texts.clear();
        self.particles.clear();
        self.strips.clear();
        self.views.clear();
        self.ui.clear();
    }

    /// What the frame shows of the world in a virtual image
    /// `virtual_size` large: through its camera, and through the world
    /// views set so far. What it does not show
    /// ([`WorldCulling::shows`]) draws no pixel, and need not be pushed.
    pub fn culling(&self, virtual_size: UVec2) -> WorldCulling {
        WorldCulling::new(self.camera.cull_rect(virtual_size), &self.views)
    }
}

impl Default for RenderFrame {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use nadir_core::GenIndex;
    use nadir_core::testing::check;

    use super::*;
    use crate::{ViewSlot, WorldView};

    fn draw(x: f32) -> TextDraw {
        let font = Handle::new(GenIndex::new(0, std::num::NonZeroU32::MIN));
        TextDraw::new(font, Vec2::new(x, 0.0))
    }

    #[test]
    fn a_text_list_keeps_each_text_with_its_draw() {
        let mut texts = TextList::new();
        assert!(texts.is_empty());
        texts.push(draw(1.0), "Hi");
        let score = 42;
        texts.write(draw(2.0), format_args!("Score {score}"));
        texts.push(draw(3.0), "");
        assert_eq!(texts.len(), 3);
        let all: Vec<(f32, &str)> = texts.iter().map(|(d, t)| (d.position.x, t)).collect();
        assert_eq!(all, [(1.0, "Hi"), (2.0, "Score 42"), (3.0, "")]);
    }

    #[test]
    fn a_text_whose_formatting_fails_is_left_out() {
        struct Fails;
        impl fmt::Display for Fails {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("half")?;
                Err(fmt::Error)
            }
        }
        let mut texts = TextList::new();
        texts.push(draw(1.0), "a");
        texts.write(draw(2.0), format_args!("{Fails}"));
        texts.push(draw(3.0), "b");
        let all: Vec<&str> = texts.iter().map(|(_, t)| t).collect();
        assert_eq!(all, ["a", "b"]);
    }

    #[test]
    fn a_frame_cleared_and_filled_again_keeps_its_buffers() {
        let mut frame = RenderFrame::new();
        let fill = |frame: &mut RenderFrame| {
            for i in 0..20 {
                frame
                    .texts
                    .write(draw(i as f32), format_args!("line {i} of the frame"));
            }
        };
        fill(&mut frame);
        frame
            .ui
            .set_view(crate::UiView::new(crate::UiScale::Free(2.0)));
        frame.ui.text(draw(0.0), "a");
        let capacity = (frame.texts.text.capacity(), frame.texts.draws.capacity());
        let pointers = (frame.texts.text.as_ptr(), frame.texts.draws.as_ptr());
        frame.clear();
        assert!(frame.texts.is_empty());
        assert!(frame.ui.is_empty());
        assert_eq!(frame.ui.view(), crate::UiView::default());
        fill(&mut frame);
        assert_eq!(
            (frame.texts.text.capacity(), frame.texts.draws.capacity()),
            capacity
        );
        assert_eq!(
            (frame.texts.text.as_ptr(), frame.texts.draws.as_ptr()),
            pointers
        );
    }

    #[test]
    fn a_cleared_frame_has_no_views_and_culls_by_its_camera_alone() {
        let size = UVec2::new(16, 16);
        let far = Camera2D {
            position: Vec2::new(500.0, 0.0),
            ..Camera2D::default()
        };
        let there = Rect::new(Vec2::new(500.0, 0.0), Vec2::new(501.0, 1.0));
        let here = Rect::new(Vec2::ZERO, Vec2::ONE);
        let mut frame = RenderFrame::new();
        frame.views.set(ViewSlot::A, WorldView::new(far, size));
        let culling = frame.culling(size);
        assert!(culling.shows(0, here) && culling.shows(0, there));
        frame.clear();
        assert!(frame.views.is_empty());
        let culling = frame.culling(size);
        assert!(culling.shows(0, here) && !culling.shows(0, there));
    }

    #[test]
    fn a_new_text_is_white_y_sorted_and_a_mask_at_its_top_left() {
        let text = draw(5.0);
        assert_eq!(
            (text.pivot, text.color, text.glyphs),
            (Vec2::ZERO, Color::WHITE, GlyphMode::Mask)
        );
        assert_eq!((text.layer, text.sort), (0, SortMode::YSort));
        assert_eq!(text.layout, TextLayout::new());
        assert_eq!(text.blend, SpriteBlend::Alpha);
    }

    #[test]
    fn a_new_sprite_is_painted_over_with_alpha() {
        let texture = Handle::new(GenIndex::new(0, std::num::NonZeroU32::MIN));
        let sprite = SpriteDraw::new(texture, Vec2::ZERO, Vec2::ONE);
        assert_eq!(sprite.blend, SpriteBlend::Alpha);
        assert_eq!(SpriteBlend::default(), SpriteBlend::Alpha);
    }

    // -- culling ------------------------------------------------------------

    /// How far apart `a` and `b` are along the axis they differ most on.
    fn apart(a: Vec2, b: Vec2) -> f32 {
        let off = (a - b).abs();
        off.x.max(off.y)
    }

    fn sprite(position: Vec2, size: Vec2) -> SpriteDraw {
        let texture = Handle::new(GenIndex::new(0, std::num::NonZeroU32::MIN));
        SpriteDraw::new(texture, position, size)
    }

    #[test]
    fn the_cull_rect_is_the_shaken_view_grown_by_half_a_virtual_pixel() {
        // The view of `view.rs`'s test: (87, 40) to (119, 58) at zoom 2,
        // whose half pixel is a quarter of a world unit.
        let camera = Camera2D {
            position: Vec2::new(100.0, 50.0),
            zoom: 2.0,
            shake: Vec2::new(3.0, -1.0),
        };
        assert_eq!(
            camera.cull_rect(UVec2::new(64, 36)),
            Rect::new(Vec2::new(86.75, 39.75), Vec2::new(119.25, 58.25))
        );
    }

    #[test]
    fn the_cull_rect_rounds_the_zoom_as_the_view_does() {
        // Zoom 2.6 draws at 3, and 0.2 at 1: a 60 × 30 image shows 20 × 10
        // world units, then 60 × 30.
        let mut camera = Camera2D {
            zoom: 2.6,
            ..Camera2D::default()
        };
        let size = UVec2::new(60, 30);
        let third = Vec2::splat(0.5 / 3.0);
        assert_eq!(
            camera.cull_rect(size),
            Rect::new(Vec2::new(-10.0, -5.0) - third, Vec2::new(10.0, 5.0) + third)
        );
        camera.zoom = 0.2;
        assert_eq!(
            camera.cull_rect(size),
            Rect::new(Vec2::new(-30.5, -15.5), Vec2::new(30.5, 15.5))
        );
    }

    #[test]
    fn an_unturned_sprite_s_bounds_are_its_quad_from_its_pivot() {
        // 12 × 20 with its feet at (100, 50).
        let mut sprite = sprite(Vec2::new(100.0, 50.0), Vec2::new(12.0, 20.0));
        assert_eq!(
            sprite.bounds(),
            Rect::new(Vec2::new(94.0, 30.0), Vec2::new(106.0, 50.0))
        );
        // A pivot a quarter of the way across mirrors to three quarters.
        sprite.pivot = Vec2::new(0.25, 1.0);
        assert_eq!(
            sprite.bounds(),
            Rect::new(Vec2::new(97.0, 30.0), Vec2::new(109.0, 50.0))
        );
        sprite.flip.x = true;
        assert_eq!(
            sprite.bounds(),
            Rect::new(Vec2::new(91.0, 30.0), Vec2::new(103.0, 50.0))
        );
        // Mirrored top to bottom, it hangs below its feet.
        sprite.flip.y = true;
        assert_eq!(
            sprite.bounds(),
            Rect::new(Vec2::new(91.0, 50.0), Vec2::new(103.0, 70.0))
        );
    }

    #[test]
    fn a_turned_sprite_s_bounds_hold_its_turned_corners() {
        // A quarter turn clockwise about its feet: the body, 20 tall, lies
        // to the right of the feet, 12 wide across them.
        let mut sprite = sprite(Vec2::new(100.0, 50.0), Vec2::new(12.0, 20.0));
        sprite.rotation = std::f32::consts::FRAC_PI_2;
        let bounds = sprite.bounds();
        for (found, expected) in [
            (bounds.min, Vec2::new(100.0, 44.0)),
            (bounds.max, Vec2::new(120.0, 56.0)),
        ] {
            assert!(apart(found, expected) < 1e-4, "{bounds:?}");
        }
        // An eighth of a turn about its center: a square 10 wide spans its
        // diagonal, 10√2, on each axis.
        let mut square = self::sprite(Vec2::ZERO, Vec2::splat(10.0));
        square.pivot = Vec2::splat(0.5);
        square.rotation = std::f32::consts::FRAC_PI_4;
        let half = 5.0 * std::f32::consts::SQRT_2;
        let bounds = square.bounds();
        assert!(
            apart(bounds.max, Vec2::splat(half)) < 1e-4
                && apart(bounds.min, Vec2::splat(-half)) < 1e-4,
            "{bounds:?}"
        );
    }

    #[test]
    fn bounds_are_the_smallest_box_round_the_corners_the_shader_draws() {
        check(
            "bounds hold the corners and touch them",
            5_000,
            |rng| {
                let mut sprite = sprite(
                    Vec2::new(rng.range(-500.0..500.0), rng.range(-500.0..500.0)),
                    Vec2::new(rng.range(-64.0..64.0), rng.range(-64.0..64.0)),
                );
                sprite.pivot = Vec2::new(rng.range(-0.5..1.5), rng.range(-0.5..1.5));
                sprite.flip = Flip {
                    x: rng.range(0..2u32) == 1,
                    y: rng.range(0..2u32) == 1,
                };
                if rng.range(0..2u32) == 1 {
                    sprite.rotation = rng.range(-10.0..10.0);
                }
                sprite
            },
            |sprite| {
                // `sprite.vert.glsl`, with the pivot mirrored as
                // `instance.rs` mirrors it.
                let mut pivot = sprite.pivot;
                if sprite.flip.x {
                    pivot.x = 1.0 - pivot.x;
                }
                if sprite.flip.y {
                    pivot.y = 1.0 - pivot.y;
                }
                let (s, c) = sprite.rotation.sin_cos();
                let corners = [Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE].map(|corner| {
                    let local = (corner - pivot) * sprite.size;
                    sprite.position
                        + Vec2::new(local.x * c - local.y * s, local.x * s + local.y * c)
                });
                let min = corners
                    .iter()
                    .fold(corners[0], |at, &corner| at.min(corner));
                let max = corners
                    .iter()
                    .fold(corners[0], |at, &corner| at.max(corner));
                let bounds = sprite.bounds();
                if apart(bounds.min, min).max(apart(bounds.max, max)) < 1e-3 {
                    Ok(())
                } else {
                    Err(format!("{bounds:?}, not {min:?} to {max:?}"))
                }
            },
        );
    }
}
