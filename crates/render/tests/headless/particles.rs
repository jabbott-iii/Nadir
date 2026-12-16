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

//! The particles' runs on a GPU: where they go among the sprites and tile
//! layers, their textures loading or failed, and the UI after them.

use std::time::Duration;

use nadir_codec::emitter::{self, EmitterDef};
use nadir_codec::{Limits, json};
use nadir_core::{IVec2, Pcg32, Rect, UVec2, Vec2};
use nadir_render::{
    Camera2D, EmitterPlace, ParticleClip, ParticlePool, RenderFrame, SortMode, SpriteDraw, Tile,
    TileLayer, TileLayerDraw, TileSet,
};

use crate::common::Stage;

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

/// An emitter of `count` still particles at once, which live 10 s.
fn burst(count: u32) -> EmitterDef {
    let text = format!(
        r##"{{ "capacity": {count}, "lifetime": [10, 10], "speed": [0, 0],
            "bursts": [{{ "at": 0, "count": {count} }}], "scale": [[0, 1]],
            "color": [[0, "#ffffff"]], "clip": "c" }}"##
    );
    let value = json::parse(&text, Limits::default()).expect("the test's JSON");
    emitter::read(&value).expect("the test's emitter")
}

/// A pool of `count` still particles made at `(x, y)`.
fn pool_at(count: u32, x: f32, y: f32) -> ParticlePool {
    let mut pool = ParticlePool::new(&burst(count), Pcg32::new(3, 4));
    let place = EmitterPlace {
        position: Vec2::new(x, y),
        direction: 0.0,
    };
    pool.update(Duration::ZERO, Some(place));
    pool
}

fn pixel(pixels: &[[u8; 4]], size: UVec2, x: u32, y: u32) -> [u8; 4] {
    pixels[(y * size.x + x) as usize]
}

#[test]
fn particles_loading_are_skipped_and_a_failed_texture_shows_its_placeholder() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("particle_placeholder", size) else {
        return;
    };
    let missing = stage.missing("missing.qoi");
    stage.finish();
    // Loading, as nothing finishes it.
    let late = stage.image("late.qoi", 1, 1, &[RED]);

    let mut frame = frame(size);
    // A region of an atlas page: the placeholder shows whole anyway.
    let uv = Rect::new(Vec2::new(0.5, 0.5), Vec2::new(0.625, 0.625));
    let failed = ParticleClip::still(missing, uv, Vec2::splat(8.0), Vec2::ZERO);
    let loading = ParticleClip::still(late, uv, Vec2::splat(2.0), Vec2::ZERO);
    frame
        .particles
        .push(&pool_at(1, 0.0, 0.0), &failed, SortMode::YSort);
    frame
        .particles
        .push(&pool_at(3, 4.0, 4.0), &loading, SortMode::YSort);
    let (stats, pixels) = stage.draw(&frame, size);
    assert_eq!(
        (stats.particles, stats.skipped, stats.batches),
        (1, 3, 1),
        "{stats:?}"
    );
    for (i, &found) in pixels.iter().enumerate() {
        let (x, y) = (i % 8, i / 8);
        let expected = if (x + y) % 2 == 0 { MAGENTA } else { CLEAR };
        assert_eq!(found, expected, "({x}, {y})");
    }
}

#[test]
fn a_run_goes_after_the_tiles_and_sprites_of_its_depth_and_the_ui_after_the_particles() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("particle_order", size) else {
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
    // At depth 5, a blue particle over both; at depth 4, one under the
    // tiles, unseen.
    let clip = ParticleClip::still(blue, Rect::default(), Vec2::splat(2.0), Vec2::ZERO);
    frame
        .particles
        .push(&pool_at(1, 2.0, 2.0), &clip, SortMode::Fixed(5));
    frame
        .particles
        .push(&pool_at(1, 6.0, 6.0), &clip, SortMode::Fixed(4));
    // The UI's white quad, whose instance follows the particles'.
    let mut quad = SpriteDraw::new(white, Vec2::new(6.0, 0.0), Vec2::splat(2.0));
    quad.pivot = Vec2::ZERO;
    frame.ui.sprite(quad);

    let (stats, pixels) = stage.draw(&frame, size);
    let at = |x, y| pixel(&pixels, size, x, y);
    assert_eq!((at(2, 2), at(3, 3)), (BLUE, BLUE), "over the sprite");
    assert_eq!((at(1, 1), at(3, 1)), (GREEN, GREEN));
    assert_eq!((at(6, 6), at(7, 7)), (RED, RED), "the tiles over depth 4");
    assert_eq!((at(6, 0), at(7, 1)), (WHITE, WHITE), "the UI");
    assert_eq!(at(5, 1), RED);
    assert_eq!(
        (
            stats.sprites,
            stats.particles,
            stats.tiles,
            stats.ui_sprites,
            stats.batches
        ),
        (1, 2, 4, 1, 3),
        "{stats:?}"
    );
}

#[test]
fn a_y_sorted_run_goes_between_the_sprites_by_its_emitter_s_y() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("particle_y_sort", size) else {
        return;
    };
    let green = stage.image("green.qoi", 1, 1, &[GREEN]);
    let blue = stage.image("blue.qoi", 1, 1, &[BLUE]);
    let white = stage.image("white.qoi", 1, 1, &[WHITE]);
    stage.finish();
    let mut frame = frame(size);
    // Green, sorted at 3, and white, sorted at 5, each over the whole view.
    for (texture, y) in [(white, 5.0), (green, 3.0)] {
        let mut sprite = SpriteDraw::new(texture, Vec2::new(0.0, y), Vec2::splat(8.0));
        sprite.pivot = Vec2::new(0.0, y / 8.0);
        frame.sprites.push(sprite);
    }
    let clip = ParticleClip::still(blue, Rect::default(), Vec2::splat(8.0), Vec2::ZERO);
    let draw = |stage: &mut Stage, frame: &mut RenderFrame, y: f32| {
        frame.particles.clear();
        frame
            .particles
            .push(&pool_at(1, 0.0, y), &clip, SortMode::YSort);
        let (_, pixels) = stage.draw(frame, size);
        pixel(&pixels, size, 4, 7)
    };
    // Emitted at y 4, its particle, which covers rows 4 to 7, is between.
    assert_eq!(draw(&mut stage, &mut frame, 4.0), WHITE);
    // At y 2, it is behind both; at 6, in front of both.
    assert_eq!(draw(&mut stage, &mut frame, 2.0), WHITE);
    assert_eq!(draw(&mut stage, &mut frame, 6.0), BLUE);
}
