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

//! Strips on a GPU: lines on the pixel grid, their textures stretched,
//! repeated, loading or failed, their blend modes, the runs drawn in one
//! draw, where they go among the tiles, sprites and particles, and the UI's.

use nadir_assets::Handle;
use nadir_core::{Color, IVec2, Rect, UVec2, Vec2};
use nadir_render::{
    Camera2D, RenderFrame, SortMode, SpriteBlend, SpriteDraw, StripDraw, StripFill, StripPoint,
    StripShape, Texture, Tile, TileLayer, TileLayerDraw, TileSet, UiView,
};

use crate::common::{Stage, blended, near};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const MAGENTA: [u8; 4] = [255, 0, 255, 255];
const CLEAR: [u8; 4] = [0, 0, 0, 255];

/// A frame whose camera shows the world from (0, 0) at the top left of a
/// view of `size`.
fn frame(size: UVec2) -> RenderFrame {
    let mut frame = RenderFrame::new();
    frame.camera = Camera2D {
        position: size.as_vec2() * 0.5,
        ..Camera2D::default()
    };
    frame
}

fn pixel(pixels: &[[u8; 4]], size: UVec2, x: u32, y: u32) -> [u8; 4] {
    pixels[(y * size.x + x) as usize]
}

/// A strip of `texture` at the fixed depth `depth` of layer 0.
fn at_depth(texture: Handle<Texture>, depth: u32) -> StripDraw {
    let mut draw = StripDraw::new(texture);
    draw.sort = SortMode::Fixed(depth);
    draw
}

/// The square from `min` to `max`, filled.
fn square(min: f32, max: f32) -> [Vec2; 4] {
    [
        Vec2::splat(min),
        Vec2::new(max, min),
        Vec2::splat(max),
        Vec2::new(min, max),
    ]
}

fn fill(points: &[Vec2]) -> StripShape<'_> {
    StripShape::Convex {
        points,
        color: Color::WHITE,
    }
}

#[test]
fn a_line_one_pixel_wide_through_whole_coordinates_covers_one_row() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_thin", size) else {
        return;
    };
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();
    // The camera off the grid by a fraction, which its origin drops.
    let mut frame = frame(size);
    frame.camera.position += Vec2::new(0.3, 0.2);
    let line = StripShape::Line {
        from: Vec2::new(1.0, 3.0),
        to: Vec2::new(7.0, 3.0),
        width: 1.0,
        color: Color::WHITE,
    };
    frame.strips.shape(StripDraw::new(white), line);
    let (stats, pixels) = stage.draw(&frame, size);
    assert_eq!((stats.strips, stats.batches), (1, 1), "{stats:?}");
    // Moved half a pixel, it covers the row from 3 to 4, and the pixels
    // from 1.5 to 7.5 along it: the middle ones all white, the rows on
    // either side clear. Its ends cross pixels' centers, which a driver
    // may draw or not.
    for x in 2..=6 {
        assert_eq!(pixel(&pixels, size, x, 3), WHITE, "({x}, 3)");
        for y in [2, 4] {
            assert_eq!(pixel(&pixels, size, x, y), CLEAR, "({x}, {y})");
        }
    }
    assert_eq!(pixel(&pixels, size, 0, 3), CLEAR);
}

#[test]
fn a_texture_stretches_along_a_strip_or_repeats() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_fill", size) else {
        return;
    };
    let pair = stage.image("pair.qoi", 2, 1, &[RED, BLUE]);
    stage.finish();
    // From (0.5, 4.5), on a pixel's center, so not moved, 3 wide: the
    // pixel at x has `u` from + x / 8 a unit of `u` along it, at its
    // center.
    let row = |from: f32, to: f32, fill: StripFill| {
        let mut frame = frame(size);
        let mut draw = StripDraw::new(pair);
        draw.fill = fill;
        let point = |x: f32, u: f32| StripPoint::new(Vec2::new(x, 4.5), 3.0, Color::WHITE, u);
        frame.strips.push(draw, &[point(0.5, from), point(8.5, to)]);
        frame
    };
    // Stretched once: `u` (2x + 1) / 16, red to x 3 and blue from x 4.
    let (_, pixels) = stage.draw(&row(0.0625, 1.0625, StripFill::Stretch), size);
    let found: Vec<[u8; 4]> = (1..=6).map(|x| pixel(&pixels, size, x, 4)).collect();
    assert_eq!(found, [RED, RED, RED, BLUE, BLUE, BLUE]);
    // Repeated each 2 pixels: `u` 0.25 + x / 2, red then blue.
    let (_, pixels) = stage.draw(&row(0.25, 4.25, StripFill::Repeat), size);
    let found: Vec<[u8; 4]> = (1..=6).map(|x| pixel(&pixels, size, x, 4)).collect();
    assert_eq!(found, [BLUE, RED, BLUE, RED, BLUE, RED]);
    // Its region's neighbors never show: a region of only the blue texel,
    // stretched, is blue all along.
    let mut frame = row(0.0625, 1.0625, StripFill::Stretch);
    frame.strips.clear();
    let mut draw = StripDraw::new(pair);
    draw.uv = Rect::new(Vec2::new(0.5, 0.0), Vec2::ONE);
    let point = |x: f32, u: f32| StripPoint::new(Vec2::new(x, 4.5), 3.0, Color::WHITE, u);
    frame
        .strips
        .push(draw, &[point(0.5, -1.0), point(8.5, 2.0)]);
    let (_, pixels) = stage.draw(&frame, size);
    assert!((1..=6).all(|x| pixel(&pixels, size, x, 4) == BLUE));
}

#[test]
fn strips_loading_are_skipped_and_a_failed_texture_shows_its_placeholder() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_placeholder", size) else {
        return;
    };
    let missing = stage.missing("missing.qoi");
    stage.finish();
    // Loading, as nothing finishes it.
    let late = stage.image("late.qoi", 1, 1, &[RED]);

    let mut frame = frame(size);
    let whole = square(0.0, 8.0);
    // A region of an atlas page: the placeholder shows whole anyway.
    let mut failed = StripDraw::new(missing);
    failed.uv = Rect::new(Vec2::splat(0.5), Vec2::splat(0.625));
    frame.strips.shape(failed, fill(&whole));
    frame.strips.shape(StripDraw::new(late), fill(&whole));
    let (stats, pixels) = stage.draw(&frame, size);
    assert_eq!(
        (stats.strips, stats.skipped, stats.batches),
        (1, 1, 1),
        "{stats:?}"
    );
    for (i, &found) in pixels.iter().enumerate() {
        let (x, y) = (i % 8, i / 8);
        let expected = if (x + y) % 2 == 0 { MAGENTA } else { CLEAR };
        assert_eq!(found, expected, "({x}, {y})");
    }
}

#[test]
fn a_strip_blends_in_its_mode_in_linear_light() {
    let size = UVec2::new(6, 2);
    let Some(mut stage) = Stage::new("strip_blend", size) else {
        return;
    };
    let back_texel = [96, 160, 224, 255];
    let back = stage.image("back.qoi", 1, 1, &[back_texel]);
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();
    let mut frame = frame(size);
    let mut ground = SpriteDraw::new(back, Vec2::ZERO, size.as_vec2());
    ground.pivot = Vec2::ZERO;
    ground.sort = SortMode::Fixed(0);
    frame.sprites.push(ground);
    // Each mode over two columns, its color the strip's tint at half alpha.
    let tint = [255, 128, 64, 128];
    let modes = [
        SpriteBlend::Alpha,
        SpriteBlend::Additive,
        SpriteBlend::Multiply,
    ];
    for (i, mode) in modes.into_iter().enumerate() {
        let mut draw = at_depth(white, 1);
        draw.blend = mode;
        let x = 2.0 * i as f32;
        let corners = [
            Vec2::new(x, 0.0),
            Vec2::new(x + 2.0, 0.0),
            Vec2::new(x + 2.0, 2.0),
            Vec2::new(x, 2.0),
        ];
        let color = Color::rgba(tint[0], tint[1], tint[2], tint[3]);
        frame.strips.shape(
            draw,
            StripShape::Convex {
                points: &corners,
                color,
            },
        );
    }
    let (stats, pixels) = stage.draw(&frame, size);
    // The ground, then a draw a mode.
    assert_eq!((stats.strips, stats.batches), (3, 4), "{stats:?}");
    for (i, mode) in modes.into_iter().enumerate() {
        let expected = blended(mode, tint, back_texel);
        for x in [2 * i as u32, 2 * i as u32 + 1] {
            let found = pixel(&pixels, size, x, 1);
            assert!(
                near(found, expected, 2),
                "{mode:?} at x {x}: {found:?}, not {expected:?}"
            );
        }
    }
}

#[test]
fn a_run_of_one_texture_and_mode_is_one_draw_and_anything_between_splits_it() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_runs", size) else {
        return;
    };
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    let green = stage.image("green.qoi", 1, 1, &[GREEN]);
    stage.finish();
    let line = |y: f32| StripShape::Line {
        from: Vec2::new(0.0, y),
        to: Vec2::new(8.0, y),
        width: 1.0,
        color: Color::WHITE,
    };
    let count = |stage: &mut Stage, frame: &RenderFrame| {
        let (stats, _) = stage.draw(frame, size);
        (stats.strips, stats.batches)
    };
    // Three at three depths, nothing between them: one draw.
    let mut frame = frame(size);
    for depth in 1..=3 {
        frame
            .strips
            .shape(at_depth(white, depth), line(depth as f32));
    }
    assert_eq!(count(&mut stage, &frame), (3, 1));
    // The middle one in another mode, or of another texture: three.
    let mut other = frame.clone();
    other.strips.clear();
    for depth in 1..=3 {
        let mut draw = at_depth(white, depth);
        if depth == 2 {
            draw.blend = SpriteBlend::Additive;
        }
        other.strips.shape(draw, line(depth as f32));
    }
    assert_eq!(count(&mut stage, &other), (3, 3));
    other.strips.clear();
    for depth in 1..=3 {
        let texture = if depth == 2 { green } else { white };
        other
            .strips
            .shape(at_depth(texture, depth), line(depth as f32));
    }
    assert_eq!(count(&mut stage, &other), (3, 3));
    // A sprite at the first one's depth goes before it: still one run.
    let mut sprite = SpriteDraw::new(green, Vec2::ZERO, Vec2::ONE);
    sprite.sort = SortMode::Fixed(1);
    frame.sprites.push(sprite);
    let (stats, _) = stage.draw(&frame, size);
    assert_eq!((stats.sprites, stats.strips, stats.batches), (1, 3, 2));
    // At the second's, between the first two: a run, the sprite, a run.
    frame.sprites.clear();
    sprite.sort = SortMode::Fixed(2);
    frame.sprites.push(sprite);
    let (stats, _) = stage.draw(&frame, size);
    assert_eq!((stats.sprites, stats.strips, stats.batches), (1, 3, 3));
}

#[test]
fn a_strip_goes_after_the_tiles_and_sprites_of_its_depth_and_the_ui_after_it() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_order", size) else {
        return;
    };
    let red = stage.image("red.qoi", 1, 1, &[RED]);
    let green = stage.image("green.qoi", 1, 1, &[GREEN]);
    let blue = stage.image("blue.qoi", 1, 1, &[BLUE]);
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();

    // Red tiles over the whole view, at depth 5 of layer 0.
    let tileset = TileSet {
        texture: red,
        columns: 1,
        rows: 1,
    };
    let mut tiles = TileLayer::new(tileset, UVec2::new(2, 2), 4.0, Vec2::ZERO);
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        tiles.set(IVec2::new(x, y), Some(Tile::new(0)));
    }
    let handle = stage.tiles.add(tiles);
    let mut frame = frame(size);
    let mut layer = TileLayerDraw::new(handle);
    layer.depth = 5;
    frame.tile_layers.push(layer);
    // A green sprite over the top-left quarter, at the tiles' depth.
    let mut sprite = SpriteDraw::new(green, Vec2::ZERO, Vec2::splat(4.0));
    sprite.pivot = Vec2::ZERO;
    sprite.sort = SortMode::Fixed(5);
    frame.sprites.push(sprite);
    // At depth 5, a blue square over both; at depth 4, one under the
    // tiles, unseen.
    let middle = square(2.0, 4.0);
    let corner = square(6.0, 8.0);
    frame.strips.shape(at_depth(blue, 5), fill(&middle));
    frame.strips.shape(at_depth(blue, 4), fill(&corner));
    // The UI's white strip, whose vertices follow the world's.
    let top = [
        Vec2::new(6.0, 0.0),
        Vec2::new(8.0, 0.0),
        Vec2::new(8.0, 2.0),
        Vec2::new(6.0, 2.0),
    ];
    frame.ui.shape(StripDraw::new(white), fill(&top));

    let (stats, pixels) = stage.draw(&frame, size);
    let at = |x, y| pixel(&pixels, size, x, y);
    assert_eq!((at(2, 2), at(3, 3)), (BLUE, BLUE), "over the sprite");
    assert_eq!((at(1, 1), at(3, 1)), (GREEN, GREEN));
    assert_eq!((at(6, 6), at(7, 7)), (RED, RED), "the tiles over depth 4");
    assert_eq!((at(6, 0), at(7, 1)), (WHITE, WHITE), "the UI");
    assert_eq!(at(5, 3), RED);
    assert_eq!(
        (
            stats.sprites,
            stats.strips,
            stats.tiles,
            stats.ui_strips,
            stats.batches,
            stats.ui_batches
        ),
        (1, 2, 4, 1, 3, 1),
        "{stats:?}"
    );
}

#[test]
fn a_ui_strip_is_cut_to_its_view_s_clip() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("strip_ui_clip", size) else {
        return;
    };
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();
    let mut frame = frame(size);
    frame
        .ui
        .set_view(UiView::default().clipped(Rect::new(Vec2::ZERO, Vec2::new(4.0, 8.0))));
    let band = [
        Vec2::new(0.0, 2.0),
        Vec2::new(8.0, 2.0),
        Vec2::new(8.0, 4.0),
        Vec2::new(0.0, 4.0),
    ];
    frame.ui.shape(StripDraw::new(white), fill(&band));
    // Wholly outside the clip: not drawn.
    let away = square(5.0, 7.0);
    frame.ui.shape(StripDraw::new(white), fill(&away));
    let (stats, pixels) = stage.draw(&frame, size);
    assert_eq!((stats.ui_strips, stats.ui_batches), (1, 1), "{stats:?}");
    for x in 0..8 {
        let expected = if x < 4 { WHITE } else { CLEAR };
        for y in [2, 3] {
            assert_eq!(pixel(&pixels, size, x, y), expected, "({x}, {y})");
        }
        assert_eq!(pixel(&pixels, size, x, 1), CLEAR);
        assert_eq!(pixel(&pixels, size, x, 6), CLEAR);
    }
}
