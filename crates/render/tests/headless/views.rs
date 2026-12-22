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

//! World views on a GPU: what each draws and leaves out, how its image
//! lands on the UI, and what it costs when nothing shows it.

use std::time::Duration;

use nadir_assets::Handle;
use nadir_codec::emitter::{self, EmitterDef};
use nadir_codec::{Limits, json};
use nadir_core::{Color, IVec2, Pcg32, Rect, UVec2, Vec2};
use nadir_gfx::{GfxError, TextureFormat};
use nadir_render::{
    Camera2D, EmitterPlace, Font, Output, ParticleClip, ParticlePool, RenderError, RenderFrame,
    SortMode, SpriteBlend, SpriteDraw, StripDraw, StripShape, TextDraw, Texture, Tile, TileLayer,
    TileLayerDraw, TileSet, UiScale, UiView, ViewImage, ViewLayers, ViewSlot, WorldView,
};

use crate::common::{Art, Stage, blended, near};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
const NONE: [u8; 4] = [0, 0, 0, 0];

fn color([r, g, b, a]: [u8; 4]) -> Color {
    Color::rgba(r, g, b, a)
}

/// The camera that shows the world from `(x, y)` at the top left of an
/// image of `size`.
fn camera(x: f32, y: f32, size: UVec2) -> Camera2D {
    Camera2D {
        position: Vec2::new(x, y) + size.as_vec2() * 0.5,
        ..Camera2D::default()
    }
}

/// A sprite of all of `texture`, its top-left corner at `(x, y)`.
fn sprite(texture: Handle<Texture>, x: f32, y: f32, size: f32) -> SpriteDraw {
    let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), Vec2::splat(size));
    sprite.pivot = Vec2::ZERO;
    sprite
}

/// The rectangle from `(x, y)`, `size` large.
fn rect(x: f32, y: f32, size: UVec2) -> Rect {
    let min = Vec2::new(x, y);
    Rect::new(min, min + size.as_vec2())
}

fn pixel(pixels: &[[u8; 4]], size: UVec2, x: u32, y: u32) -> [u8; 4] {
    pixels[(y * size.x + x) as usize]
}

/// The pixels of an output `size` large from `(x, y)`, row by row.
fn region(pixels: &[[u8; 4]], size: UVec2, x: u32, y: u32, part: UVec2) -> Vec<[u8; 4]> {
    (0..part.y)
        .flat_map(|row| (0..part.x).map(move |column| (x + column, y + row)))
        .map(|(x, y)| pixel(pixels, size, x, y))
        .collect()
}

/// An emitter of `count` still white particles at once in `layer`.
fn burst(count: u32, layer: u8) -> EmitterDef {
    let text = format!(
        r##"{{ "capacity": {count}, "lifetime": [10, 10], "speed": [0, 0],
            "bursts": [{{ "at": 0, "count": {count} }}], "scale": [[0, 1]],
            "color": [[0, "#ffffff"]], "clip": "c", "layer": {layer} }}"##
    );
    let value = json::parse(&text, Limits::default()).expect("the test's JSON");
    emitter::read(&value).expect("the test's emitter")
}

/// Adds `count` particles in `layer`, all at `(x, y)`, each all of `texture`
/// 2 units large, its top-left corner there.
fn push_particles(
    frame: &mut RenderFrame,
    texture: Handle<Texture>,
    count: u32,
    layer: u8,
    x: f32,
    y: f32,
) {
    let mut pool = ParticlePool::new(&burst(count, layer), Pcg32::new(3, 4));
    let place = EmitterPlace {
        position: Vec2::new(x, y),
        direction: 0.0,
    };
    pool.update(Duration::ZERO, Some(place));
    let whole = Rect::new(Vec2::ZERO, Vec2::ONE);
    let clip = ParticleClip::still(texture, whole, Vec2::splat(2.0), Vec2::ZERO);
    frame.particles.push(&pool, &clip, SortMode::YSort);
}

/// Adds the square from `(x, y)`, 2 units large, of `texture` as a strip.
fn push_strip(frame: &mut RenderFrame, texture: Handle<Texture>, layer: u8, x: f32, y: f32) {
    let mut draw = StripDraw::new(texture);
    draw.layer = layer;
    frame.strips.shape(draw, square(&corners(x, y)));
}

fn corners(x: f32, y: f32) -> [Vec2; 4] {
    [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)].map(|(dx, dy)| Vec2::new(x + dx, y + dy))
}

fn square(points: &[Vec2]) -> StripShape<'_> {
    StripShape::Convex {
        points,
        color: Color::WHITE,
    }
}

/// A font whose A is a block of 2 × 2.
fn block_font(stage: &mut Stage) -> Handle<Font> {
    let block = Art {
        id: 'A',
        rows: &["##", "##"],
        offset: (0, 0),
        advance: 2,
    };
    stage.font("block", 2, &[block], 'A', &[])
}

/// A tile layer of one cell, 2 units large, at `(x, y)`.
fn one_tile(texture: Handle<Texture>, x: f32, y: f32) -> TileLayer {
    let set = TileSet {
        texture,
        columns: 1,
        rows: 1,
    };
    let mut layer = TileLayer::new(set, UVec2::ONE, 2.0, Vec2::new(x, y));
    layer.set(IVec2::ZERO, Some(Tile::new(0)));
    layer
}

#[test]
fn a_view_masked_to_one_layer_draws_only_that_layer_of_every_kind() {
    let output = UVec2::new(20, 8);
    let Some(mut stage) = Stage::new("view_layers", output) else {
        return;
    };
    let red = stage.image("red.qoi", 1, 1, &[RED]);
    let green = stage.image("green.qoi", 1, 1, &[GREEN]);
    let font = block_font(&mut stage);
    stage.finish();

    // Far from what the camera sees, a row of 2 × 2 blocks in layer 7, all
    // green, and one of layer 3 under it, all red: a sprite, a tile, a
    // particle, a strip and a glyph.
    let mut frame = RenderFrame::new();
    for (layer, texture, y) in [(7, green, 0.0), (3, red, 2.0)] {
        let mut block = sprite(texture, 100.0, y, 2.0);
        block.layer = layer;
        frame.sprites.push(block);
        let tiles = stage.tiles.add(one_tile(texture, 102.0, y));
        let mut draw = TileLayerDraw::new(tiles);
        draw.layer = layer;
        frame.tile_layers.push(draw);
        push_particles(&mut frame, texture, 1, layer, 104.0, y);
        push_strip(&mut frame, texture, layer, 106.0, y);
        let mut text = TextDraw::new(font, Vec2::new(108.0, y));
        text.layer = layer;
        text.color = color(if layer == 7 { GREEN } else { RED });
        frame.texts.push(text, "A");
    }
    let size = UVec2::new(10, 4);
    let mut view = WorldView::new(camera(100.0, 0.0, size), size);
    view.clear = color(BLUE);
    frame
        .ui
        .view_image(ViewImage::new(ViewSlot::B, rect(4.0, 2.0, size)));

    let row = |shown: bool, color: [u8; 4]| vec![if shown { color } else { BLUE }; 20];
    let both = ViewLayers::only(3).with(7);
    for (layers, top, bottom) in [
        (ViewLayers::only(7), true, false),
        (ViewLayers::only(3), false, true),
        (both, true, true),
        (ViewLayers::ALL, true, true),
        (ViewLayers::ALL.without(7), false, true),
        (ViewLayers::NONE, false, false),
    ] {
        view.layers = layers;
        frame.views.set(ViewSlot::B, view);
        let (stats, pixels) = stage.draw(&frame, output);
        let expected = [row(top, GREEN), row(bottom, RED)].concat();
        assert_eq!(region(&pixels, output, 4, 2, size), expected, "{layers:?}");
        let outside = pixels.iter().filter(|&&pixel| pixel == BLACK).count();
        assert_eq!(outside, 160 - 40, "{layers:?}: only the image is drawn");

        // Five draws a layer: none can join another.
        let layers_drawn = u32::from(top) + u32::from(bottom);
        assert_eq!((stats.views, stats.ui_views, stats.ui_batches), (1, 1, 1));
        assert_eq!(stats.view_draws, 5 * layers_drawn, "{layers:?}");
        // The camera sees none of it.
        assert_eq!(
            (stats.sprites, stats.tiles, stats.strips, stats.glyphs),
            (0, 0, 0, 0)
        );
        assert_eq!((stats.culled_glyphs, stats.skipped), (2, 0));
    }
}

/// Fills `frame` with 330 sprites, tiles, texts, particles and strips about
/// (0, 0) to (400, 100), in every blend mode, turned and not, with one
/// texture that failed.
fn crowd(
    stage: &mut Stage,
    frame: &mut RenderFrame,
    textures: [Handle<Texture>; 3],
    font: Handle<Font>,
) {
    let mut rng = Pcg32::new(16, 5);
    let blends = [
        SpriteBlend::Alpha,
        SpriteBlend::Additive,
        SpriteBlend::Multiply,
    ];
    let mut place = |step: f32| {
        let x = rng.range(0u32..400) as f32 + step;
        (x, rng.range(0u32..100) as f32 + step)
    };
    let set = TileSet {
        texture: textures[0],
        columns: 1,
        rows: 1,
    };
    let mut ground = TileLayer::new(set, UVec2::new(50, 12), 8.0, Vec2::ZERO);
    for y in 0..12 {
        for x in (y % 3..50).step_by(3) {
            ground.set(IVec2::new(x, y), Some(Tile::new(0)));
        }
    }
    let ground = stage.tiles.add(ground);
    frame.tile_layers.push(TileLayerDraw::new(ground));
    for i in 0..330usize {
        let (x, y) = place(0.25);
        let mut draw = sprite(textures[i % 3], x, y, 6.0);
        draw.layer = (i % 4) as u8;
        draw.blend = blends[i / 3 % 3];
        draw.color = Color::rgba(255, 200, (i % 256) as u8, 180);
        if i % 5 == 0 {
            draw.rotation = i as f32;
        }
        frame.sprites.push(draw);
        if i % 6 == 0 {
            let (x, y) = place(0.0);
            push_particles(frame, textures[i / 6 % 3], 2, (i % 4) as u8, x, y);
            let (x, y) = place(0.5);
            push_strip(frame, textures[i / 6 % 3], (i % 4) as u8, x, y);
            let mut text = TextDraw::new(font, Vec2::new(x, y));
            text.layer = (i % 4) as u8;
            text.color = Color::rgba(250, 250, 90, 200);
            frame.texts.push(text, "AA A");
        }
    }
}

#[test]
fn a_view_draws_what_the_camera_would_and_the_world_is_as_without_it() {
    let size = UVec2::new(64, 48);
    let Some(mut stage) = Stage::new("view_same", size) else {
        return;
    };
    let four = [WHITE, GREEN, [90, 40, 200, 255], [255, 255, 255, 90]];
    let textures = [
        stage.image("four.qoi", 2, 2, &four),
        stage.image("half.qoi", 1, 1, &[[255, 120, 60, 128]]),
        stage.missing("missing.qoi"),
    ];
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    let font = block_font(&mut stage);
    stage.finish();
    let mut frame = RenderFrame::new();
    frame.clear = Color::rgb(60, 60, 70);
    crowd(&mut stage, &mut frame, textures, font);

    // The world from three places, each by the camera into an output of the
    // image's own size.
    let mut near_zoom = camera(280.0, 20.0, size);
    near_zoom.zoom = 2.0;
    near_zoom.shake = Vec2::new(1.5, 0.0);
    let cameras = [
        camera(10.3, 5.6, size),
        camera(150.0, 40.0, size),
        near_zoom,
    ];
    let direct = cameras.map(|camera| {
        frame.camera = camera;
        let (stats, pixels) = stage.draw(&frame, size);
        assert_eq!(
            stats.sprites, 330,
            "the renderer culls no sprite: {stats:?}"
        );
        (stats, pixels)
    });
    for (pixels, other) in [(0, 1), (1, 2), (2, 0)] {
        assert_ne!(
            direct[pixels].1, direct[other].1,
            "three different pictures"
        );
    }

    // The first by the camera, scaled up twice, and the others by views
    // whose images the UI shows pixel for pixel below it, with a panel and
    // a strip of the UI beside them.
    let output = UVec2::new(140, 160);
    frame.camera = cameras[0];
    let panel = UVec2::new(4, 4);
    for with_views in [false, true] {
        frame.ui.clear();
        frame.ui.set_view(UiView::new(UiScale::Free(1.0)));
        frame.ui.sprite({
            let mut sprite = sprite(white, 136.0, 0.0, 4.0);
            sprite.color = color(GREEN);
            sprite
        });
        frame.ui.shape(
            StripDraw::new(white),
            StripShape::Convex {
                points: &corners(136.0, 10.0),
                color: color(RED),
            },
        );
        if with_views {
            for (slot, camera, x) in [
                (ViewSlot::D, cameras[1], 0.0),
                (ViewSlot::A, cameras[2], 70.0),
            ] {
                let mut view = WorldView::new(camera, size);
                view.clear = frame.clear;
                frame.views.set(slot, view);
                frame
                    .ui
                    .view_image(ViewImage::new(slot, rect(x, 0.0, size)));
            }
        }
        let (stats, pixels) = stage.draw(&frame, output);
        // The upscaled world is 128 × 96, at (6, 32), under the images.
        let below = UVec2::new(128, 80);
        let world = region(&pixels, output, 6, 48, below);
        for (at, &found) in (0..).zip(&world) {
            let (x, y) = (at % below.x / 2, (at / below.x + 16) / 2);
            assert_eq!(found, pixel(&direct[0].1, size, x, y), "({x}, {y})");
        }
        assert_eq!(region(&pixels, output, 136, 0, panel), [GREEN; 16]);
        let strip = region(&pixels, output, 136, 10, UVec2::new(2, 2));
        assert_eq!(strip, [RED; 4], "the UI's strip");

        let main = direct[0].0;
        assert_eq!(
            (stats.glyphs, stats.tiles, stats.chunks, stats.particles),
            (main.glyphs, main.tiles, main.chunks, main.particles)
        );
        assert_eq!((stats.texts, stats.culled_glyphs), (55, main.culled_glyphs));
        assert_eq!((stats.ui_sprites, stats.ui_strips), (1, 1));
        if !with_views {
            assert_eq!((stats.views, stats.view_draws, stats.ui_views), (0, 0, 0));
            assert_eq!((stats.sprites, stats.strips), (330, 55));
            continue;
        }
        assert_eq!((stats.views, stats.ui_views), (2, 2));
        assert!(stats.view_draws > 20, "{stats:?}");
        // What the camera misses is now left out of its own pass.
        assert!(stats.sprites < 120 && stats.sprites > 20, "{stats:?}");
        assert!(stats.strips < 30 && stats.strips > 2, "{stats:?}");
        for (x, camera) in [(0, 1), (70, 2)] {
            let image = region(&pixels, output, x, 0, size);
            let differ = image.iter().zip(&direct[camera].1);
            let differ = differ.filter(|(a, b)| a != b).count();
            assert_eq!(differ, 0, "the image at {x}");
        }
    }
}

#[test]
fn an_image_is_the_right_way_up_scaled_to_its_rectangle_and_clear_where_empty() {
    let output = UVec2::new(12, 12);
    let Some(mut stage) = Stage::new("view_image", output) else {
        return;
    };
    let four = stage.image("four.qoi", 2, 2, &[RED, GREEN, BLUE, NONE]);
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();
    let size = UVec2::new(3, 2);
    let mut frame = RenderFrame::new();
    frame.sprites.push(sprite(four, 50.0, 0.0, 2.0));
    let view = WorldView::new(camera(50.0, 0.0, size), size);
    frame.views.set(ViewSlot::A, view);
    // A white panel, the image over it twice as large, and its left half
    // again, cut by a clip.
    frame.ui.sprite(sprite(white, 0.0, 0.0, 12.0));
    let twice = UVec2::new(6, 4);
    frame
        .ui
        .view_image(ViewImage::new(ViewSlot::A, rect(1.0, 1.0, twice)));
    frame
        .ui
        .set_view(UiView::default().clipped(rect(1.0, 7.0, UVec2::new(3, 4))));
    frame
        .ui
        .view_image(ViewImage::new(ViewSlot::A, rect(1.0, 7.0, twice)));
    let (stats, pixels) = stage.draw(&frame, output);
    let (top, bottom) = (
        [RED, RED, GREEN, GREEN, WHITE, WHITE],
        [BLUE, BLUE, WHITE, WHITE, WHITE, WHITE],
    );
    let expected = [top, top, bottom, bottom].concat();
    assert_eq!(region(&pixels, output, 1, 1, twice), expected);
    let cut = [RED, RED, GREEN, WHITE, WHITE, WHITE];
    let cut = [cut, cut, [BLUE, BLUE, WHITE, WHITE, WHITE, WHITE]].concat();
    assert_eq!(region(&pixels, output, 1, 7, UVec2::new(6, 3)), cut);
    // One view, drawn once for its two images.
    assert_eq!((stats.views, stats.view_draws), (1, 1));
    assert_eq!((stats.ui_views, stats.ui_sprites), (2, 1));
    assert_eq!(stats.ui_batches, 3, "a clip parts the images' draws");
}

#[test]
fn an_image_blends_over_the_ui_as_what_it_holds_would() {
    let output = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("view_blend", output) else {
        return;
    };
    let ground = [40, 90, 160, 255];
    let half = [230, 120, 60, 128];
    let panel = stage.image("panel.qoi", 1, 1, &[ground]);
    let shown = stage.image("half.qoi", 1, 1, &[half]);
    stage.finish();
    let size = UVec2::new(4, 4);
    let mut draw = |view: &dyn Fn(&mut WorldView), sprite_: Option<SpriteBlend>, tint: Color| {
        let mut frame = RenderFrame::new();
        if let Some(blend) = sprite_ {
            let mut sprite = sprite(shown, 50.0, 0.0, 4.0);
            sprite.blend = blend;
            frame.sprites.push(sprite);
        }
        let mut set = WorldView::new(camera(50.0, 0.0, size), size);
        view(&mut set);
        frame.views.set(ViewSlot::C, set);
        frame.ui.sprite(sprite(panel, 0.0, 0.0, 8.0));
        let mut image = ViewImage::new(ViewSlot::C, rect(2.0, 2.0, size));
        image.color = tint;
        frame.ui.view_image(image);
        let (_, pixels) = stage.draw(&frame, output);
        assert_eq!(pixel(&pixels, output, 0, 0), ground);
        pixel(&pixels, output, 4, 4)
    };
    let as_is = |_: &mut WorldView| {};
    // What is half transparent, or adds light, does to the panel under the
    // image what it would do drawn on the panel itself.
    for blend in [SpriteBlend::Alpha, SpriteBlend::Additive] {
        let found = draw(&as_is, Some(blend), Color::WHITE);
        let expected = blended(blend, half, ground);
        assert!(
            near(found, expected, 2),
            "{blend:?}: {found:?} {expected:?}"
        );
    }
    // So does a half-transparent clear color.
    let found = draw(&|view| view.clear = color(half), None, Color::WHITE);
    let expected = blended(SpriteBlend::Alpha, half, ground);
    assert!(near(found, expected, 2), "clear: {found:?} {expected:?}");
    // A tint colors the image, and its alpha fades it.
    let found = draw(
        &|view| view.clear = Color::WHITE,
        None,
        Color::rgba(230, 120, 60, 128),
    );
    assert!(near(found, expected, 2), "tint: {found:?} {expected:?}");
    let found = draw(&|view| view.clear = Color::WHITE, None, Color::TRANSPARENT);
    assert_eq!(found, ground, "faded to nothing");
}

#[test]
fn a_view_nothing_shows_is_not_drawn_and_an_image_with_no_view_is_skipped() {
    let output = UVec2::new(12, 12);
    let Some(mut stage) = Stage::new("view_unshown", output) else {
        return;
    };
    let red = stage.image("red.qoi", 1, 1, &[RED]);
    stage.finish();
    let late = stage.image("late.qoi", 1, 1, &[RED]);
    let size = UVec2::new(4, 4);
    let mut frame = RenderFrame::new();
    frame.sprites.push(sprite(red, 50.0, 0.0, 4.0));
    frame.sprites.push(sprite(late, 50.0, 0.0, 4.0));
    push_particles(&mut frame, late, 3, 0, 50.0, 0.0);
    frame
        .views
        .set(ViewSlot::A, WorldView::new(camera(50.0, 0.0, size), size));

    // Set, but no image shows it; the three particles wait for their
    // texture in the camera's pass, wherever they are.
    let (stats, pixels) = stage.draw(&frame, output);
    assert_eq!((stats.views, stats.view_draws, stats.ui_views), (0, 0, 0));
    assert_eq!(stats.skipped, 3);
    assert!(pixels.iter().all(|&pixel| pixel == BLACK));

    // Its image out of its clip.
    let clip = rect(0.0, 0.0, UVec2::new(4, 4));
    frame.ui.set_view(UiView::default().clipped(clip));
    let image = |slot| ViewImage::new(slot, rect(4.0, 0.0, size));
    frame.ui.view_image(image(ViewSlot::A));
    let (stats, _) = stage.draw(&frame, output);
    assert_eq!((stats.views, stats.ui_views, stats.skipped), (0, 0, 3));

    // Shown: the sprite and the particles not ready count for the view too.
    frame.ui.set_view(UiView::default());
    frame.ui.view_image(image(ViewSlot::A));
    let (stats, pixels) = stage.draw(&frame, output);
    assert_eq!((stats.views, stats.view_draws, stats.ui_views), (1, 1, 1));
    assert_eq!(stats.skipped, 3 + 1 + 3);
    assert_eq!(pixel(&pixels, output, 4, 0), RED);

    // An image of a slot with no view, and one of a view with no pixels.
    frame.ui.clear();
    frame.views.set(
        ViewSlot::B,
        WorldView::new(camera(50.0, 0.0, size), UVec2::new(4, 0)),
    );
    frame.ui.view_image(image(ViewSlot::B));
    frame.ui.view_image(image(ViewSlot::D));
    let (stats, pixels) = stage.draw(&frame, output);
    assert_eq!((stats.views, stats.ui_views, stats.skipped), (0, 0, 3 + 2));
    assert!(pixels.iter().all(|&pixel| pixel == BLACK));
}

#[test]
fn a_view_too_large_for_the_device_is_an_error_and_the_next_frame_draws() {
    let output = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("view_too_large", output) else {
        return;
    };
    let red = stage.image("red.qoi", 1, 1, &[RED]);
    stage.finish();
    let mut frame = RenderFrame::new();
    frame.sprites.push(sprite(red, 50.0, 0.0, 8.0));
    let largest = stage.device.caps().max_texture_size;
    let size = UVec2::new(largest + 1, 1);
    frame
        .views
        .set(ViewSlot::A, WorldView::new(camera(50.0, 0.0, size), size));
    frame
        .ui
        .view_image(ViewImage::new(ViewSlot::A, rect(0.0, 0.0, output)));
    let target = stage
        .device
        .create_render_target(output, TextureFormat::Rgba8Srgb)
        .expect("an output");
    stage.device.begin_offscreen_frame().expect("a frame");
    let refused = stage.renderer.render(
        &mut stage.device,
        &stage.server,
        &stage.tiles,
        &frame,
        Output {
            target: target.into(),
            size: output,
        },
    );
    stage
        .device
        .end_offscreen_frame()
        .expect("the end of the frame");
    assert!(
        matches!(refused, Err(RenderError::Gfx(GfxError::TooLarge { .. }))),
        "{refused:?}"
    );

    frame.views.set(
        ViewSlot::A,
        WorldView::new(camera(50.0, 0.0, output), output),
    );
    let (stats, pixels) = stage.draw(&frame, output);
    assert_eq!(stats.views, 1);
    assert!(pixels.iter().all(|&pixel| pixel == RED));
}
