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

//! The renderer's golden scenes, which `cargo xtask golden` compares with
//! `tests/golden/<scene>.qoi` (`docs/04-quality.md`, ADR-0017).
//!
//! Each scene renders into an output target and checks a few of its
//! pixels. When `NADIR_GOLDEN_DIR` names a directory, it also writes all of
//! them there, as `<scene>.pam`, for xtask to compare. Without it the
//! scenes still render, so that a scene that fails fails `cargo test` too.
//!
//! So that every GPU draws them alike:
//! - colors are sRGB bytes, and texel alphas are 0 or 255
//! - every sprite is drawn at a whole number of pixels per texel, with its
//!   corner on a whole pixel, and unrotated
//! - tints are white, or have channels of 0 and 255 only

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use nadir_core::{Color, IVec2, Pcg32, Rect, UVec2, Vec2};
use nadir_gfx::Device;
use nadir_render::{
    Align, Camera2D, EmitterPlace, Flip, FrameStats, GlyphMode, ParticleClip, ParticleFrame,
    ParticlePool, RenderFrame, SortMode, SpriteBlend, SpriteDraw, StripDraw, StripFill, StripPoint,
    StripShape, TextDraw, Tile, TileLayer, TileLayerDraw, TileSet, UiScale, UiView, Upscale,
};

use crate::common::{Art, EXPECT_RENDERER, Stage, blended, near};

/// Names the directory the scenes write their pixels to.
const DIR_VAR: &str = "NADIR_GOLDEN_DIR";

/// What a scene drew: its size and pixels, from the top row.
struct Shot {
    size: UVec2,
    pixels: Vec<[u8; 4]>,
}

/// Defines a scene: a test that makes a stage of the virtual resolution
/// `$virtual`, runs `$body` (which renders, checks some pixels into
/// `$checks` and returns the [`Shot`]), and saves the shot under the
/// test's own name. Two scenes cannot share a name, and none can forget to
/// save.
///
/// A failed check fails the test only once the pixels are saved, so that
/// `cargo xtask golden` can still show how the scene differs.
macro_rules! scene {
    ($(#[$meta:meta])* fn $name:ident($stage:ident: $virtual:expr, $checks:ident) $body:block) => {
        $(#[$meta])*
        #[test]
        fn $name() {
            let Some(mut stage) = Stage::new(stringify!($name), $virtual) else { return };
            let mut checks = Checks::default();
            let shot = {
                let $stage: &mut Stage = &mut stage;
                let $checks: &mut Checks = &mut checks;
                $body
            };
            save(stringify!($name), &stage.device, &shot);
            check_renderer(&stage.device, &mut checks);
            assert!(checks.0.is_empty(), "{}", checks.0.join("\n"));
        }
    };
}

/// The checks of a scene's pixels that failed.
#[derive(Default)]
struct Checks(Vec<String>);

impl Checks {
    /// Checks the pixel at `(x, y)` from the top left against `expected`,
    /// within 2 a channel.
    #[track_caller]
    fn pixel(&mut self, shot: &Shot, (x, y): (i32, i32), expected: [u8; 4]) {
        let found = (0..shot.size.x as i32)
            .contains(&x)
            .then_some(())
            .and((0..shot.size.y as i32).contains(&y).then_some(()))
            .map(|()| shot.pixels[(y as u32 * shot.size.x + x as u32) as usize]);
        if found.is_none_or(|found| !near(found, expected, 2)) {
            let line = std::panic::Location::caller().line();
            self.0.push(format!(
                "line {line}: ({x}, {y}) is {found:?}, not {expected:?}"
            ));
        }
    }

    /// Checks that `holds` holds.
    #[track_caller]
    fn that(&mut self, holds: bool, what: &str) {
        if !holds {
            let line = std::panic::Location::caller().line();
            self.0.push(format!("line {line}: {what}"));
        }
    }
}

/// Checks that the renderer is the one `NADIR_EXPECT_GL_RENDERER` asks
/// for. It runs after the scene is saved, which names the renderer, so
/// that xtask can say how to choose another.
fn check_renderer(device: &Device, checks: &mut Checks) {
    let expected = env::var(EXPECT_RENDERER).unwrap_or_default();
    let renderer = &device.caps().renderer;
    checks.that(
        renderer.contains(&expected),
        &format!("the renderer is `{renderer}`, and {EXPECT_RENDERER} asks for `{expected}`"),
    );
}

/// Writes the shot as `<name>.pam` (Netpbm PAM, RGBA8, from the top row)
/// in the `NADIR_GOLDEN_DIR` directory, if it is set, as gfx's scenes do.
/// The header names the renderer in a `# renderer` comment.
fn save(name: &str, device: &Device, shot: &Shot) {
    assert_eq!(shot.pixels.len(), (shot.size.x * shot.size.y) as usize);
    let Some(dir) = env::var_os(DIR_VAR).filter(|dir| !dir.is_empty()) else {
        return;
    };
    // The header is one line of text a field: keep the name to printable
    // ASCII.
    let renderer: String = device
        .caps()
        .renderer
        .chars()
        .map(|c| {
            if c == ' ' || c.is_ascii_graphic() {
                c
            } else {
                '?'
            }
        })
        .collect();
    let (width, height) = (shot.size.x, shot.size.y);
    let mut bytes = format!(
        "P7\nWIDTH {width}\nHEIGHT {height}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\n\
         # renderer {renderer}\nENDHDR\n"
    )
    .into_bytes();
    bytes.extend_from_slice(shot.pixels.as_flattened());
    let dir = Path::new(&dir);
    fs::create_dir_all(dir).expect("the golden directory");
    let path = dir.join(format!("{name}.pam"));
    // A file that is there already is another scene's, or a stale one: xtask
    // empties the directory before each run.
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .unwrap_or_else(|error| panic!("cannot create `{}`: {error}", path.display()));
    file.write_all(&bytes).expect("the scene's pixels written");
}

/// Renders `frame` into an output of `size`.
fn shoot(stage: &mut Stage, frame: &RenderFrame, size: UVec2) -> Shot {
    shoot_counting(stage, frame, size).0
}

/// Renders `frame` into an output of `size`, and says what it drew.
fn shoot_counting(stage: &mut Stage, frame: &RenderFrame, size: UVec2) -> (Shot, FrameStats) {
    let (stats, pixels) = stage.draw(frame, size);
    (Shot { size, pixels }, stats)
}

const fn opaque(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

const CLEAR_PIXEL: [u8; 4] = [0, 0, 0, 0];
const SKY: [u8; 4] = opaque(90, 140, 200);
const LEAVES: [u8; 4] = opaque(34, 139, 34);
const BARK: [u8; 4] = opaque(101, 67, 33);
const CLOTH: [u8; 4] = opaque(40, 80, 200);
const BUCKLE: [u8; 4] = opaque(255, 255, 255);
const EARTH: [u8; 4] = opaque(120, 100, 60);
const GRASS: [u8; 4] = opaque(140, 120, 80);
const MAGENTA: [u8; 4] = opaque(255, 0, 255);
const BLACK: [u8; 4] = opaque(0, 0, 0);

/// A tree, 24×48: leaves over its top 32 rows, and a trunk 8 wide below.
fn tree() -> Vec<[u8; 4]> {
    (0..24 * 48)
        .map(|i| {
            let (x, y) = (i % 24, i / 24);
            match (x, y) {
                (_, 0..32) => LEAVES,
                (8..16, _) => BARK,
                _ => CLEAR_PIXEL,
            }
        })
        .collect()
}

/// A person, 12×20, with a buckle on their left: what flips shows.
fn person() -> Vec<[u8; 4]> {
    (0..12 * 20)
        .map(|i| {
            let (x, y) = (i % 12, i / 12);
            if (1..3).contains(&x) && (14..16).contains(&y) {
                BUCKLE
            } else {
                CLOTH
            }
        })
        .collect()
}

/// Ground, 32×16, in rows of earth and grass.
fn ground() -> Vec<[u8; 4]> {
    (0..32 * 16)
        .map(|i| if (i / 32) % 2 == 0 { EARTH } else { GRASS })
        .collect()
}

scene! {
    /// A person behind a tree, another in front of it, a ground decal, and
    /// a missing texture's placeholder. They are submitted in the reverse of
    /// the order they are drawn in, and the person behind has their feet
    /// only 8 pixels above the tree's: sorting by the sprite's middle or
    /// top would draw them in front.
    fn y_sort(stage: UVec2::new(320, 180), checks) {
        let tree = stage.image("tree.qoi", 24, 48, &tree());
        let person = stage.image("person.qoi", 12, 20, &person());
        let ground = stage.image("ground.qoi", 32, 16, &ground());
        let ghost = stage.missing("ghost.qoi");
        stage.finish();

        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(160.0, 90.0),
            ..Camera2D::default()
        };
        frame.clear = Color::rgb(SKY[0], SKY[1], SKY[2]);
        let sprite = |texture, x: f32, y: f32, w: f32, h: f32| {
            let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), Vec2::new(w, h));
            sprite.layer = 1;
            sprite
        };
        // In front: feet at 140, flipped. Corner (158, 120).
        let mut front = sprite(person, 164.0, 140.0, 12.0, 20.0);
        front.flip = Flip { x: true, y: false };
        frame.sprites.push(front);
        // The tree: feet at 132. Corner (148, 84); leaves to 116, trunk at
        // x 156 to 164.
        frame.sprites.push(sprite(tree, 160.0, 132.0, 24.0, 48.0));
        // Behind: feet at 124. Corner (150, 104).
        frame.sprites.push(sprite(person, 156.0, 124.0, 12.0, 20.0));
        // A missing texture, 16×16 (two pixels a placeholder texel), with
        // the uv of an atlas region it does not have. Corner (212, 84).
        let mut missing = sprite(ghost, 220.0, 100.0, 16.0, 16.0);
        missing.uv = Rect::new(Vec2::new(0.25, 0.25), Vec2::new(0.5, 0.5));
        frame.sprites.push(missing);
        // Ground, 64×32 (two pixels a texel), under everything in layer 0.
        // Corner (128, 118).
        let mut decal = SpriteDraw::new(ground, Vec2::new(160.0, 150.0), Vec2::new(64.0, 32.0));
        decal.sort = SortMode::Fixed(0);
        frame.sprites.push(decal);

        let shot = shoot(stage, &frame, UVec2::new(320, 180));
        checks.pixel(&shot, (5, 5), SKY);
        checks.pixel(&shot, (155, 110), LEAVES);
        checks.pixel(&shot, (152, 120), CLOTH);
        checks.pixel(&shot, (151, 118), BUCKLE);
        checks.pixel(&shot, (160, 125), CLOTH);
        // The trunk, between the two people; the ground beside it.
        checks.pixel(&shot, (157, 125), BARK);
        checks.pixel(&shot, (155, 128), GRASS);
        // The flipped buckle is on the right.
        checks.pixel(&shot, (167, 134), BUCKLE);
        checks.pixel(&shot, (159, 134), CLOTH);
        checks.pixel(&shot, (212, 84), MAGENTA);
        checks.pixel(&shot, (214, 84), BLACK);
        checks.pixel(&shot, (227, 99), MAGENTA);
        checks.pixel(&shot, (130, 145), GRASS);
        checks.pixel(&shot, (130, 147), EARTH);
        shot
    }
}

/// The virtual resolution of the upscale scenes.
const SMALL: UVec2 = UVec2::new(64, 36);
const DARK: [u8; 4] = opaque(32, 32, 32);
const YELLOW: [u8; 4] = opaque(255, 255, 0);

/// Draws the small scene: a block, a person, and a yellow dot in each
/// corner of the virtual image, so that its edges show. Returns the shot
/// of an output of `size`, after checking where the image lands.
fn upscaled(stage: &mut Stage, checks: &mut Checks, size: UVec2) -> Shot {
    let dot = stage.image("dot.qoi", 1, 1, &[[255, 255, 255, 255]]);
    let block = stage.image("block.qoi", 16, 8, &vec![CLOTH; 16 * 8]);
    let person = stage.image("person.qoi", 12, 20, &person());
    stage.finish();

    let mut frame = RenderFrame::new();
    frame.camera = Camera2D {
        position: SMALL.as_vec2() * 0.5,
        ..Camera2D::default()
    };
    frame.clear = Color::rgb(DARK[0], DARK[1], DARK[2]);
    for (x, y) in [(0.0, 0.0), (63.0, 0.0), (0.0, 35.0), (63.0, 35.0)] {
        let mut corner = SpriteDraw::new(dot, Vec2::new(x, y), Vec2::ONE);
        corner.pivot = Vec2::ZERO;
        corner.color = Color::rgb(255, 255, 0);
        frame.sprites.push(corner);
    }
    let mut wall = SpriteDraw::new(block, Vec2::new(8.0, 8.0), Vec2::new(16.0, 8.0));
    wall.pivot = Vec2::ZERO;
    frame.sprites.push(wall);
    frame.sprites.push(SpriteDraw::new(
        person,
        Vec2::new(40.0, 32.0),
        Vec2::new(12.0, 20.0),
    ));

    let shot = shoot(stage, &frame, size);
    let Upscale { factor, rect } = stage.renderer.upscale(size);
    let f = factor as i32;
    let (min, max) = (rect.min, rect.max);
    // Each corner dot fills its f×f square, and the bar is just outside.
    checks.pixel(&shot, (min.x, min.y), YELLOW);
    checks.pixel(&shot, (min.x + f - 1, min.y + f - 1), YELLOW);
    checks.pixel(&shot, (min.x + f, min.y + f), DARK);
    checks.pixel(&shot, (max.x - 1, max.y - 1), YELLOW);
    checks.pixel(&shot, (max.x - f, min.y), YELLOW);
    checks.pixel(&shot, (min.x, max.y - f), YELLOW);
    if min.x > 0 {
        checks.pixel(&shot, (min.x - 1, min.y), DARK);
        checks.pixel(&shot, (max.x, max.y - 1), DARK);
    }
    if min.y > 0 {
        checks.pixel(&shot, (min.x, min.y - 1), DARK);
        checks.pixel(&shot, (max.x - 1, max.y), DARK);
    }
    // The block's top left, at virtual (8, 8).
    checks.pixel(&shot, (min.x + 8 * f, min.y + 8 * f), CLOTH);
    // The mouse maps to what is drawn.
    let camera = frame.camera;
    let screen = stage
        .renderer
        .world_to_screen(&camera, size, Vec2::new(63.0, 35.0));
    checks.that(
        screen == (max - IVec2::splat(f)).as_vec2(),
        &format!("the bottom-right dot is drawn at {screen:?}"),
    );
    let world = stage.renderer.screen_to_world(
        &camera,
        size,
        Vec2::new(min.x as f32 + 0.5, min.y as f32 + 0.5),
    );
    checks.that(
        (0.0..1.0).contains(&world.x) && (0.0..1.0).contains(&world.y),
        &format!("the top-left pixel is world {world:?}"),
    );
    shot
}

scene! {
    /// An exact fit: five times, with no bars.
    fn upscale_320x180(stage: SMALL, checks) {
        let shot = upscaled(stage, checks, UVec2::new(320, 180));
        checks.that(stage.renderer.upscale(shot.size).factor == 5, "a factor of 5");
        shot
    }
}

scene! {
    /// Wide enough for four, high enough for five: four, with bars all
    /// round.
    fn upscale_300x200(stage: SMALL, checks) {
        let shot = upscaled(stage, checks, UVec2::new(300, 200));
        checks.that(stage.renderer.upscale(shot.size).factor == 4, "a factor of 4");
        shot
    }
}

scene! {
    /// High enough for four only, with bars of uneven widths: 38 and 39 at
    /// the sides, 1 and 2 above and below.
    fn upscale_333x147(stage: SMALL, checks) {
        let shot = upscaled(stage, checks, UVec2::new(333, 147));
        checks.that(stage.renderer.upscale(shot.size).factor == 4, "a factor of 4");
        shot
    }
}

const GRASS_TILE: [u8; 4] = opaque(60, 140, 60);
const GRASS_DOT: [u8; 4] = opaque(40, 100, 40);
const PATH: [u8; 4] = opaque(190, 160, 110);
const WATER: [u8; 4] = opaque(40, 80, 200);
const RIPPLE: [u8; 4] = opaque(150, 190, 255);
const ARROW: [u8; 4] = opaque(230, 120, 30);
const ARROW_BACK: [u8; 4] = opaque(80, 50, 20);
const ROOF: [u8; 4] = opaque(150, 50, 40);

/// The tile set of the tile scene: 8 × 4 tiles of 16 texels, numbered
/// row by row.
/// - 0: grass, with two dark dots
/// - 1: path
/// - 2 and 3: water, with a ripple on row 4, then on row 10
/// - 5: an arrow, light on its left with a white mark at its top left, dark
///   on its right: what flips show
/// - 6: roof
/// - 7 over 15: a tree, a tall tile: leaves, then a trunk 4 texels wide
/// - the rest: clear
fn tile_atlas() -> Vec<[u8; 4]> {
    (0..128 * 64)
        .map(|i| {
            let (x, y) = (i % 128, i / 128);
            let (tile, tx, ty) = (x / 16 + y / 16 * 8, x % 16, y % 16);
            match tile {
                0 if (3..5).contains(&tx) && (3..5).contains(&ty) => GRASS_DOT,
                0 if (11..13).contains(&tx) && (9..11).contains(&ty) => GRASS_DOT,
                0 => GRASS_TILE,
                1 => PATH,
                2 if ty == 4 => RIPPLE,
                3 if ty == 10 => RIPPLE,
                2 | 3 => WATER,
                5 if tx < 4 && ty < 4 => BUCKLE,
                5 if tx < 8 => ARROW,
                5 => ARROW_BACK,
                6 => ROOF,
                7 => LEAVES,
                15 if (6..10).contains(&tx) => BARK,
                _ => CLEAR_PIXEL,
            }
        })
        .collect()
}

scene! {
    /// Tile layers among sprites. A ground layer of grass, a path and
    /// animated water, at time 0, crosses from its first chunk into its
    /// second at x = 160, where four arrows show the flips. A decal in the
    /// ground's layer and depth lies over it. A tree from the tile set, a
    /// tall tile, is a y-sorted sprite between two people. A roof layer in
    /// a higher layer covers a third person, and a layer whose tile set
    /// failed shows its placeholder in every tile.
    fn tile_layers(stage: UVec2::new(320, 180), checks) {
        let atlas = stage.image("tiles.qoi", 128, 64, &tile_atlas());
        let person = stage.image("person.qoi", 12, 20, &person());
        let yellow = stage.image("yellow.qoi", 1, 1, &[[255, 255, 0, 255]]);
        let ghost = stage.missing("ghost.qoi");
        stage.finish();
        let set = TileSet { texture: atlas, columns: 8, rows: 4 };

        // 44 × 12 cells of 16 pixels from x = -352: cell 22 is at x = 0,
        // and chunk 1 starts at cell 32, x = 160.
        let mut ground = TileLayer::new(set, UVec2::new(44, 12), 16.0, Vec2::new(-352.0, 0.0));
        for y in 0..12 {
            for x in 0..44 {
                let tile = match (x, y) {
                    (_, 8) => Tile::new(1),
                    (24..28, 2..5) => Tile::animated(2, 2, 250),
                    _ => Tile::new(0),
                };
                ground.set(IVec2::new(x, y), Some(tile));
            }
        }
        // At y = 96: plain, flipped across, flipped down, both.
        for (x, (fx, fy)) in (30..).zip([(false, false), (true, false), (false, true), (true, true)]) {
            let mut arrow = Tile::new(5);
            arrow.flip = Flip { x: fx, y: fy };
            ground.set(IVec2::new(x, 6), Some(arrow));
        }
        let mut roof = TileLayer::new(set, UVec2::new(4, 2), 16.0, Vec2::new(240.0, 32.0));
        for y in 0..2 {
            for x in 0..4 {
                roof.set(IVec2::new(x, y), Some(Tile::new(6)));
            }
        }
        let broken = TileSet { texture: ghost, ..set };
        let mut lost = TileLayer::new(broken, UVec2::new(2, 1), 16.0, Vec2::new(8.0, 152.0));
        lost.set(IVec2::new(0, 0), Some(Tile::new(3)));
        lost.set(IVec2::new(1, 0), Some(Tile::new(4)));

        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(160.0, 90.0),
            ..Camera2D::default()
        };
        frame.clear = Color::rgb(SKY[0], SKY[1], SKY[2]);
        // The roof first: layers are drawn by layer and depth, whatever
        // their order here.
        frame.tile_layers.push(TileLayerDraw {
            layer: 2,
            ..TileLayerDraw::new(stage.tiles.add(roof))
        });
        frame.tile_layers.push(TileLayerDraw::new(stage.tiles.add(ground)));
        frame.tile_layers.push(TileLayerDraw::new(stage.tiles.add(lost)));

        // The decal: 24 × 8 from (60, 140), over the path.
        let mut decal = SpriteDraw::new(yellow, Vec2::new(60.0, 140.0), Vec2::new(24.0, 8.0));
        decal.pivot = Vec2::ZERO;
        decal.sort = SortMode::Fixed(0);
        frame.sprites.push(decal);
        let standing = |texture, x: f32, y: f32, size: Vec2| {
            let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), size);
            sprite.layer = 1;
            sprite
        };
        // The tree: feet at (216, 112), so (208, 80) to (224, 112), its trunk
        // at x 214 to 218 below y 96.
        let mut tree = standing(atlas, 216.0, 112.0, Vec2::new(16.0, 32.0));
        tree.uv = set.block_uv(7, UVec2::new(1, 2));
        // In front: feet at 126, corner (210, 106). Behind: feet at 104,
        // corner (210, 84). Under the roof: feet at 70, corner (250, 50).
        frame.sprites.push(standing(person, 216.0, 126.0, Vec2::new(12.0, 20.0)));
        frame.sprites.push(tree);
        frame.sprites.push(standing(person, 216.0, 104.0, Vec2::new(12.0, 20.0)));
        frame.sprites.push(standing(person, 256.0, 70.0, Vec2::new(12.0, 20.0)));

        let (shot, stats) = shoot_counting(stage, &frame, UVec2::new(320, 180));
        // Grass on both sides of the chunk edge, with its dots: cell 22's
        // at (3, 3), cell 33's at x 176 + 11, y 9.
        checks.pixel(&shot, (0, 0), GRASS_TILE);
        checks.pixel(&shot, (3, 3), GRASS_DOT);
        checks.pixel(&shot, (187, 9), GRASS_DOT);
        checks.pixel(&shot, (186, 9), GRASS_TILE);
        checks.pixel(&shot, (100, 130), PATH);
        // Water at time 0: the first frame, rippled on its row 4.
        checks.pixel(&shot, (40, 37), WATER);
        checks.pixel(&shot, (40, 36), RIPPLE);
        checks.pixel(&shot, (40, 42), WATER);
        // The arrows, at x 128, 144, 160 and 176, y 96: the white mark in
        // the top left, the top right, the bottom left, the bottom right.
        checks.pixel(&shot, (128, 96), BUCKLE);
        checks.pixel(&shot, (130, 104), ARROW);
        checks.pixel(&shot, (141, 104), ARROW_BACK);
        checks.pixel(&shot, (159, 96), BUCKLE);
        checks.pixel(&shot, (144, 104), ARROW_BACK);
        checks.pixel(&shot, (160, 111), BUCKLE);
        checks.pixel(&shot, (160, 96), ARROW);
        checks.pixel(&shot, (191, 111), BUCKLE);
        checks.pixel(&shot, (176, 96), ARROW_BACK);
        // The decal over the path.
        checks.pixel(&shot, (60, 140), YELLOW);
        checks.pixel(&shot, (59, 140), PATH);
        // The tree's leaves over the person behind; its trunk between the
        // two; the person in front over the trunk.
        checks.pixel(&shot, (212, 90), LEAVES);
        checks.pixel(&shot, (215, 100), BARK);
        checks.pixel(&shot, (211, 100), CLOTH);
        checks.pixel(&shot, (215, 110), CLOTH);
        checks.pixel(&shot, (215, 114), CLOTH);
        // The roof over the person beneath it, who shows below it.
        checks.pixel(&shot, (252, 55), ROOF);
        checks.pixel(&shot, (252, 66), CLOTH);
        checks.pixel(&shot, (239, 40), GRASS_TILE);
        // The failed layer: the placeholder's checker in each tile, two
        // pixels a texel.
        checks.pixel(&shot, (8, 152), MAGENTA);
        checks.pixel(&shot, (10, 152), BLACK);
        checks.pixel(&shot, (24, 152), MAGENTA);
        checks.pixel(&shot, (26, 152), BLACK);
        checks.pixel(&shot, (40, 152), GRASS_TILE);
        // Two chunks of the ground (32 + 12 columns of 12 rows), the roof's
        // and the failed layer's.
        checks.that(
            (stats.chunks, stats.tiles) == (4, 44 * 12 + 8 + 2),
            &format!("{} chunks and {} tiles drawn", stats.chunks, stats.tiles),
        );
        checks.that(
            (stats.sprites, stats.batches) == (5, 4),
            &format!("{} sprites in {} batches", stats.sprites, stats.batches),
        );
        shot
    }
}

/// The colors of the animated scene's tiles, each with a white mark in its
/// top-left 4 × 4 texels.
const FRAMES: [[u8; 4]; 8] = [
    opaque(255, 0, 0),
    opaque(0, 255, 0),
    opaque(0, 0, 255),
    opaque(255, 255, 0),
    opaque(0, 255, 255),
    opaque(255, 0, 255),
    opaque(255, 128, 0),
    opaque(128, 0, 255),
];

/// Draws four animated tiles, of 16 pixels, at `ms` milliseconds:
/// - 2 frames of 100 ms from tile 0
/// - 3 frames of 150 ms from tile 2, flipped across
/// - 4 frames of 50 ms from tile 5, which wrap round past tile 7 to 0
/// - tile 7, still, flipped down
///
/// `expected` is each cell's tile at that time.
fn animated(stage: &mut Stage, checks: &mut Checks, ms: u64, expected: [usize; 4]) -> Shot {
    let texels: Vec<[u8; 4]> = (0..128 * 16)
        .map(|i| {
            let (x, y) = (i % 128, i / 128);
            if x % 16 < 4 && y < 4 {
                BUCKLE
            } else {
                FRAMES[x / 16]
            }
        })
        .collect();
    let atlas = stage.image("frames.qoi", 128, 16, &texels);
    stage.finish();
    let set = TileSet {
        texture: atlas,
        columns: 8,
        rows: 1,
    };
    let mut tiles = TileLayer::new(set, UVec2::new(4, 1), 16.0, Vec2::ZERO);
    let mut across = Tile::animated(2, 3, 150);
    across.flip.x = true;
    let mut down = Tile::new(7);
    down.flip.y = true;
    let cells = [
        Tile::animated(0, 2, 100),
        across,
        Tile::animated(5, 4, 50),
        down,
    ];
    for (x, tile) in (0..).zip(cells) {
        tiles.set(IVec2::new(x, 0), Some(tile));
    }
    let size = UVec2::new(64, 16);
    let mut frame = RenderFrame::new();
    frame.camera.position = size.as_vec2() * 0.5;
    frame.time = Duration::from_millis(ms);
    frame
        .tile_layers
        .push(TileLayerDraw::new(stage.tiles.add(tiles)));
    let shot = shoot(stage, &frame, size);
    for (cell, tile) in expected.into_iter().enumerate() {
        checks.pixel(&shot, (cell as i32 * 16 + 8, 8), FRAMES[tile]);
    }
    // The marks: top left, top right, top left, bottom left.
    checks.pixel(&shot, (0, 0), BUCKLE);
    checks.pixel(&shot, (31, 0), BUCKLE);
    checks.pixel(&shot, (16, 0), FRAMES[expected[1]]);
    checks.pixel(&shot, (32, 0), BUCKLE);
    checks.pixel(&shot, (48, 15), BUCKLE);
    checks.pixel(&shot, (48, 0), FRAMES[7]);
    shot
}

scene! {
    /// The animated tiles at 0 ms: each on its first frame.
    fn animated_tiles_0ms(stage: UVec2::new(64, 16), checks) {
        animated(stage, checks, 0, [0, 2, 5, 7])
    }
}

scene! {
    /// The animated tiles at 350 ms: frame 1 of 2, frame 2 of 3, and frame
    /// 3 of 4, which is tile 8, past the last: tile 0.
    fn animated_tiles_350ms(stage: UVec2::new(64, 16), checks) {
        animated(stage, checks, 350, [1, 4, 0, 7])
    }
}

/// The glyphs of the text scene's font: 3 × 5 on lines 7 high, each 1 below
/// the line's top and 4 apart, but `J`, which reaches 1 left of the pen, and
/// `O`, 5 × 5 with a black ring, as an outline would be. It has no `X`.
const LETTERS: &[Art] = &[
    Art {
        id: 'A',
        rows: &[".#.", "#.#", "###", "#.#", "#.#"],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: 'E',
        rows: &["###", "#..", "##.", "#..", "###"],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: 'I',
        rows: &["###", ".#.", ".#.", ".#.", "###"],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: 'J',
        rows: &["..#", "..#", "..#", "#.#", ".#."],
        offset: (-1, 1),
        advance: 3,
    },
    Art {
        id: 'O',
        rows: &["ooooo", "o###o", "o###o", "o###o", "ooooo"],
        offset: (0, 0),
        advance: 6,
    },
    Art {
        id: 'T',
        rows: &["###", ".#.", ".#.", ".#.", ".#."],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: 'V',
        rows: &["#.#", "#.#", "#.#", "#.#", ".#."],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: '?',
        rows: &["##.", "..#", ".#.", "...", ".#."],
        offset: (0, 1),
        advance: 4,
    },
    Art {
        id: ' ',
        rows: &[],
        offset: (0, 0),
        advance: 2,
    },
];

const PANEL: [u8; 4] = opaque(0, 0, 128);
const INK: [u8; 4] = opaque(255, 255, 255);
const GOLD: [u8; 4] = opaque(255, 255, 0);
const CYAN: [u8; 4] = opaque(0, 255, 255);
const RED: [u8; 4] = opaque(255, 0, 0);

scene! {
    /// Text in a pixel font: three lines aligned left, in the middle and
    /// right in a box 40 wide, over a panel at the same depth; a paragraph
    /// wrapped at 24, kerned, with a glyph that reaches left of its block; a
    /// run of color; a character the font lacks, drawn as its fallback; a
    /// glyph with a black ring drawn with its own colors, and as a mask; and
    /// a text placed by its middle.
    fn text_alignment(stage: UVec2::new(96, 64), checks) {
        let font = stage.font("letters", 7, LETTERS, '?', &[('A', 'V', -1), ('V', 'A', -1)]);
        let panel = stage.image("panel.qoi", 1, 1, &[PANEL]);
        stage.finish();

        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(48.0, 32.0),
            ..Camera2D::default()
        };
        frame.clear = Color::rgb(DARK[0], DARK[1], DARK[2]);
        let mut backing = SpriteDraw::new(panel, Vec2::new(4.0, 4.0), Vec2::new(40.0, 21.0));
        backing.pivot = Vec2::ZERO;
        backing.sort = SortMode::Fixed(0);
        frame.sprites.push(backing);
        let text = |x: f32, y: f32| {
            let mut text = TextDraw::new(font, Vec2::new(x, y));
            text.sort = SortMode::Fixed(0);
            text
        };
        for (row, align) in [Align::Left, Align::Center, Align::Right].into_iter().enumerate() {
            let mut line = text(4.0, 4.0 + 7.0 * row as f32);
            line.layout.max_width = Some(40);
            line.layout.align = align;
            frame.texts.push(line, "TIE");
        }
        let mut paragraph = text(48.0, 4.0);
        paragraph.layout.max_width = Some(24);
        frame.texts.push(paragraph, "AVA TIE JAV");
        frame.texts.push(text(48.0, 30.0), "T{c:#ff0}IE{/c}A");
        frame.texts.push(text(4.0, 30.0), "AXE");
        let mut ringed = text(4.0, 44.0);
        ringed.glyphs = GlyphMode::Rgba;
        frame.texts.push(ringed, "O");
        let mut masked = text(12.0, 44.0);
        masked.color = Color::rgb(0, 255, 255);
        frame.texts.push(masked, "O");
        let mut middle = text(72.0, 50.0);
        middle.pivot = Vec2::new(0.5, 0.5);
        middle.color = Color::rgb(255, 0, 0);
        frame.texts.push(middle, "TI");

        let (shot, stats) = shoot_counting(stage, &frame, UVec2::new(96, 64));
        checks.that(
            (stats.texts, stats.skipped_texts, stats.sprites) == (9, 0, 1),
            &format!("{stats:?}"),
        );
        // Left: T's top at (4..7, 5), its stem at x 5; the panel beside it.
        checks.pixel(&shot, (5, 5), INK);
        checks.pixel(&shot, (5, 8), INK);
        checks.pixel(&shot, (4, 8), PANEL);
        checks.pixel(&shot, (3, 5), DARK);
        // In the middle: (40 - 12) / 2 = 14 in.
        checks.pixel(&shot, (19, 12), INK);
        checks.pixel(&shot, (18, 14), PANEL);
        // Right: 28 in, so E's right edge is the box's.
        checks.pixel(&shot, (33, 19), INK);
        checks.pixel(&shot, (42, 19), INK);
        checks.pixel(&shot, (43, 19), PANEL);
        // The paragraph: V kerned to 51, A to 54; the line breaks before
        // JAV, whose J reaches to 47, left of the block.
        checks.pixel(&shot, (51, 5), INK);
        checks.pixel(&shot, (55, 5), INK);
        checks.pixel(&shot, (70, 5), INK);
        checks.pixel(&shot, (49, 12), INK);
        checks.pixel(&shot, (47, 15), INK);
        checks.pixel(&shot, (48, 15), DARK);
        checks.pixel(&shot, (52, 12), INK);
        // The run: I and E gold, T and A not.
        checks.pixel(&shot, (49, 31), INK);
        checks.pixel(&shot, (53, 31), GOLD);
        checks.pixel(&shot, (57, 31), GOLD);
        checks.pixel(&shot, (61, 31), INK);
        // X is the fallback, `?`, 4 in, kerned with nothing.
        checks.pixel(&shot, (8, 31), INK);
        checks.pixel(&shot, (10, 31), DARK);
        checks.pixel(&shot, (10, 32), INK);
        checks.pixel(&shot, (13, 31), INK);
        // The ring: black with its own colors, cyan as a mask.
        checks.pixel(&shot, (4, 44), BLACK);
        checks.pixel(&shot, (6, 46), INK);
        checks.pixel(&shot, (12, 44), CYAN);
        checks.pixel(&shot, (14, 46), CYAN);
        // By its middle: 8 × 7 about (72, 50), the half pixel rounded up.
        checks.pixel(&shot, (69, 47), RED);
        checks.pixel(&shot, (73, 47), RED);
        checks.pixel(&shot, (71, 47), DARK);
        checks.pixel(&shot, (69, 50), RED);
        checks.pixel(&shot, (67, 47), DARK);
        shot
    }
}

const MAROON: [u8; 4] = opaque(128, 0, 0);

scene! {
    /// The UI over a world upscaled by 2 into 151 × 91, bars of 11 and 12,
    /// and 9 and 10, around it: in pixel UI, a panel with its label, a text
    /// cut by a clip through a glyph, a sprite cut at the image's corner,
    /// and a sprite under a panel at a free scale of 3, pushed later, which
    /// reaches over the bars, with its label.
    fn ui_pass(stage: SMALL, checks) {
        let font = stage.font("letters", 7, LETTERS, '?', &[('A', 'V', -1), ('V', 'A', -1)]);
        let ground = stage.image("ground.qoi", 1, 1, &[GRASS]);
        let panel = stage.image("panel.qoi", 1, 1, &[PANEL]);
        let red = stage.image("red.qoi", 1, 1, &[RED]);
        let gold = stage.image("gold.qoi", 1, 1, &[GOLD]);
        let maroon = stage.image("maroon.qoi", 1, 1, &[MAROON]);
        stage.finish();

        let rect = |texture, x: f32, y: f32, w: f32, h: f32| {
            let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), Vec2::new(w, h));
            sprite.pivot = Vec2::ZERO;
            sprite
        };
        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(32.0, 18.0),
            ..Camera2D::default()
        };
        frame.clear = Color::rgb(DARK[0], DARK[1], DARK[2]);
        frame.sprites.push(rect(ground, 0.0, 0.0, 64.0, 36.0));
        // Pixel UI, two output pixels a unit from (11, 9).
        frame.ui.sprite(rect(panel, 2.0, 2.0, 24.0, 9.0));
        frame.ui.text(TextDraw::new(font, Vec2::new(4.0, 3.0)), "TIE");
        let clip = Rect::new(Vec2::new(30.0, 2.0), Vec2::new(38.0, 9.0));
        frame.ui.set_view(UiView::default().clipped(clip));
        frame.ui.text(TextDraw::new(font, Vec2::new(30.0, 2.0)), "AVA TIE");
        frame.ui.set_view(UiView::default());
        frame.ui.sprite(rect(red, 60.0, 30.0, 8.0, 8.0));
        frame.ui.sprite(rect(gold, 0.0, 26.0, 10.0, 6.0));
        // Three output pixels a unit from the output's corner.
        frame.ui.set_view(UiView::new(UiScale::Free(3.0)));
        frame.ui.sprite(rect(maroon, 2.0, 21.0, 12.0, 8.0));
        let mut label = TextDraw::new(font, Vec2::new(3.0, 22.0));
        label.color = Color::rgb(255, 255, 0);
        frame.ui.text(label, "TI");

        let (shot, stats) = shoot_counting(stage, &frame, UVec2::new(151, 91));
        checks.that(
            (stats.sprites, stats.texts, stats.ui_sprites, stats.ui_texts, stats.ui_glyphs)
                == (1, 0, 4, 3, 8),
            &format!("{stats:?}"),
        );
        // The bars, and the image's corner.
        checks.pixel(&shot, (5, 5), DARK);
        checks.pixel(&shot, (140, 50), DARK);
        checks.pixel(&shot, (10, 9), DARK);
        checks.pixel(&shot, (11, 9), GRASS);
        // The panel from (15, 13) to (63, 31), and T's top row and stem.
        checks.pixel(&shot, (15, 13), PANEL);
        checks.pixel(&shot, (14, 13), GRASS);
        checks.pixel(&shot, (62, 30), PANEL);
        checks.pixel(&shot, (63, 30), GRASS);
        checks.pixel(&shot, (19, 17), INK);
        checks.pixel(&shot, (24, 18), INK);
        checks.pixel(&shot, (21, 19), INK);
        checks.pixel(&shot, (19, 19), PANEL);
        // AVA, kerned, the second A cut after two of its three columns;
        // the T after it is past the clip.
        checks.pixel(&shot, (83, 19), INK);
        checks.pixel(&shot, (86, 19), INK);
        checks.pixel(&shot, (87, 19), GRASS);
        checks.pixel(&shot, (95, 15), GRASS);
        // Red from (131, 69), cut at the image's corner.
        checks.pixel(&shot, (131, 69), RED);
        checks.pixel(&shot, (130, 69), GRASS);
        checks.pixel(&shot, (138, 80), RED);
        checks.pixel(&shot, (139, 80), DARK);
        checks.pixel(&shot, (138, 81), DARK);
        // The free panel from (6, 63) to (42, 87), over the gold sprite and
        // the bars.
        checks.pixel(&shot, (12, 62), GOLD);
        checks.pixel(&shot, (12, 63), MAROON);
        checks.pixel(&shot, (30, 72), MAROON);
        checks.pixel(&shot, (6, 63), MAROON);
        checks.pixel(&shot, (41, 86), MAROON);
        checks.pixel(&shot, (42, 86), DARK);
        // Its T in gold: three pixels a texel from (9, 69).
        checks.pixel(&shot, (9, 69), GOLD);
        checks.pixel(&shot, (17, 71), GOLD);
        checks.pixel(&shot, (12, 72), GOLD);
        checks.pixel(&shot, (9, 72), MAROON);
        shot
    }
}

const DUSK: [u8; 4] = opaque(24, 32, 64);
const SAND: [u8; 4] = opaque(224, 216, 192);
const ORANGE: [u8; 4] = opaque(255, 140, 0);
const AZURE: [u8; 4] = opaque(0, 160, 255);
/// Transparent, but white: what a mode that read the color alone would
/// show.
const WHITE_CLEAR: [u8; 4] = [255, 255, 255, 0];

/// A spot, 8×8: a ring of clear white, a ring of clear black, and a middle
/// of orange beside azure.
fn spot() -> Vec<[u8; 4]> {
    (0..8 * 8)
        .map(|i| match (i % 8, i / 8) {
            (0 | 7, _) | (_, 0 | 7) => WHITE_CLEAR,
            (1 | 6, _) | (_, 1 | 6) => CLEAR_PIXEL,
            (2..4, _) => ORANGE,
            _ => AZURE,
        })
        .collect()
}

/// A glyph 4×4: a ring with a clear middle.
const RING: Art = Art {
    id: 'o',
    rows: &["####", "#..#", "#..#", "####"],
    offset: (0, 0),
    advance: 5,
};

scene! {
    /// Each blend mode, a row each (alpha, additive, multiply), over a dark
    /// half and a light half: in each half a sprite in the world, a text in
    /// yellow, and a sprite in the UI. The sprites' rings are clear, white
    /// outside and black inside, and show the background in every mode;
    /// their middles are orange and azure, painted, added, then
    /// multiplied.
    fn blend_modes(stage: UVec2::new(96, 72), checks) {
        let font = stage.font("ring", 4, &[RING], 'o', &[]);
        let back = stage.image("back.qoi", 2, 1, &[DUSK, SAND]);
        let spot = stage.image("spot.qoi", 8, 8, &spot());
        stage.finish();

        let rect = |texture, x: f32, y: f32, w: f32, h: f32| {
            let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), Vec2::new(w, h));
            sprite.pivot = Vec2::ZERO;
            sprite.sort = SortMode::Fixed(1);
            sprite
        };
        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(48.0, 36.0),
            ..Camera2D::default()
        };
        let mut ground = rect(back, 0.0, 0.0, 96.0, 72.0);
        ground.sort = SortMode::Fixed(0);
        frame.sprites.push(ground);
        let modes = [SpriteBlend::Alpha, SpriteBlend::Additive, SpriteBlend::Multiply];
        for (row, blend) in (0u8..).zip(modes) {
            let y = 4.0 + 24.0 * f32::from(row);
            for x in [0.0, 48.0] {
                frame.sprites.push(SpriteDraw {
                    blend,
                    ..rect(spot, x + 4.0, y, 16.0, 16.0)
                });
                let mut text = TextDraw::new(font, Vec2::new(x + 22.0, y + 6.0));
                text.color = Color::rgb(YELLOW[0], YELLOW[1], YELLOW[2]);
                text.sort = SortMode::Fixed(1);
                text.blend = blend;
                frame.texts.push(text, "o");
                frame.ui.sprite(SpriteDraw {
                    blend,
                    ..rect(spot, x + 28.0, y, 16.0, 16.0)
                });
            }
        }

        let (shot, stats) = shoot_counting(stage, &frame, UVec2::new(96, 72));
        checks.that(
            (stats.sprites, stats.glyphs, stats.batches, stats.ui_sprites, stats.ui_batches)
                == (7, 6, 7, 6, 3),
            &format!("a batch a run of one mode: {stats:?}"),
        );
        for (row, blend) in (0..).zip(modes) {
            let y = 4 + 24 * row;
            for (x, back) in [(0, DUSK), (48, SAND)] {
                let mode = |color| blended(blend, color, back);
                // The world's sprite: its rings, then its middle.
                checks.pixel(&shot, (x + 4, y + 6), back);
                checks.pixel(&shot, (x + 7, y + 6), back);
                checks.pixel(&shot, (x + 9, y + 6), mode(ORANGE));
                checks.pixel(&shot, (x + 13, y + 10), mode(AZURE));
                // The ring of the text, and its clear middle.
                checks.pixel(&shot, (x + 22, y + 6), mode(YELLOW));
                checks.pixel(&shot, (x + 25, y + 9), mode(YELLOW));
                checks.pixel(&shot, (x + 23, y + 7), back);
                // The UI's sprite.
                checks.pixel(&shot, (x + 28, y + 6), back);
                checks.pixel(&shot, (x + 31, y + 6), back);
                checks.pixel(&shot, (x + 33, y + 6), mode(ORANGE));
                checks.pixel(&shot, (x + 37, y + 10), mode(AZURE));
                // Between the rows, the background.
                checks.pixel(&shot, (x + 12, y + 18), back);
            }
        }
        shot
    }
}

/// Two frames of a particle side by side, each 2×2: orange, then azure.
fn sparks() -> Vec<[u8; 4]> {
    (0..4 * 2)
        .map(|i| if i % 4 < 2 { ORANGE } else { AZURE })
        .collect()
}

/// An emitter file of `members`, as the cook would check it.
fn emitter(members: &str) -> nadir_codec::emitter::EmitterDef {
    let value = nadir_codec::json::parse(members, nadir_codec::Limits::default())
        .expect("the scene's JSON");
    nadir_codec::emitter::read(&value).expect("the scene's emitter")
}

scene! {
    /// A burst of four particles flying right from (12, 24), at 10 pixels
    /// a second, born 0, 0.2, 0.6 and 0.8 s into it and drawn at 1 s: at
    /// x 22, 20, 16 and 14, the two oldest showing their clip's second
    /// frame. They are y-sorted at the burst's y, 24: in front of a sprite
    /// sorted at 20 and behind a post sorted at 30, and added to what is
    /// under them. Above, in layer 1, a particle at a fixed depth goes in
    /// front of a sprite at the same depth.
    fn particle_burst(stage: UVec2::new(64, 48), checks) {
        let back = stage.image("back.qoi", 1, 1, &[DUSK]);
        let behind = stage.image("behind.qoi", 1, 1, &[SAND]);
        let post = stage.image("post.qoi", 1, 1, &[BARK]);
        let leaves = stage.image("leaves.qoi", 1, 1, &[LEAVES]);
        let sparks = stage.image("sparks.qoi", 4, 2, &sparks());
        stage.finish();

        let sprite = |texture, position: Vec2, size: Vec2, pivot: Vec2| {
            let mut sprite = SpriteDraw::new(texture, position, size);
            sprite.pivot = pivot;
            sprite
        };
        let mut frame = RenderFrame::new();
        frame.camera = Camera2D {
            position: Vec2::new(32.0, 24.0),
            ..Camera2D::default()
        };
        let mut ground = sprite(back, Vec2::ZERO, Vec2::new(64.0, 48.0), Vec2::ZERO);
        ground.sort = SortMode::Fixed(0);
        frame.sprites.push(ground);
        // Sorted at its top, 20, it reaches down past the particles.
        frame.sprites.push(sprite(behind, Vec2::new(23.0, 20.0), Vec2::new(6.0, 10.0), Vec2::new(0.5, 0.0)));
        // Sorted at its feet, 30, it reaches up past them.
        frame.sprites.push(sprite(post, Vec2::new(15.0, 30.0), Vec2::new(2.0, 10.0), Vec2::new(0.5, 1.0)));
        let mut top = sprite(leaves, Vec2::new(36.0, 6.0), Vec2::splat(8.0), Vec2::ZERO);
        top.layer = 1;
        top.sort = SortMode::Fixed(0);
        frame.sprites.push(top);

        let frame_of = |x: f32| ParticleFrame {
            texture: sparks,
            uv: Rect::new(Vec2::new(x, 0.0), Vec2::new(x + 0.5, 1.0)),
            size: Vec2::splat(2.0),
            pivot: Vec2::ZERO,
            duration: Duration::from_millis(500),
        };
        let clip = ParticleClip::new(vec![frame_of(0.0), frame_of(0.5)], false).expect("frames");
        let mut burst = ParticlePool::new(
            &emitter(r##"{ "capacity": 8, "lifetime": [10, 10], "speed": [10, 10],
                "bursts": [{ "at": 0, "count": 1 }, { "at": 0.2, "count": 1 },
                           { "at": 0.6, "count": 1 }, { "at": 0.8, "count": 1 }],
                "scale": [[0, 1]], "color": [[0, "#ffffff"]], "clip": "sparks",
                "blend": "additive" }"##),
            Pcg32::new(1, 1),
        );
        let place = |x, y| Some(EmitterPlace { position: Vec2::new(x, y), direction: 0.0 });
        burst.update(Duration::from_secs(1), place(12.0, 24.0));
        frame.particles.push(&burst, &clip, SortMode::YSort);
        let mut still = ParticlePool::new(
            &emitter(r##"{ "capacity": 1, "lifetime": [10, 10], "speed": [0, 0],
                "bursts": [{ "at": 0, "count": 1 }], "scale": [[0, 2]],
                "color": [[0, "#ffffff"]], "clip": "sparks", "layer": 1 }"##),
            Pcg32::new(1, 2),
        );
        still.update(Duration::from_secs(1), place(38.0, 8.0));
        frame.particles.push(&still, &clip, SortMode::Fixed(0));

        let (shot, stats) = shoot_counting(stage, &frame, UVec2::new(64, 48));
        checks.that(
            (stats.sprites, stats.particles, stats.batches, stats.skipped) == (4, 5, 6, 0),
            &format!("four sprites and two runs, a batch each: {stats:?}"),
        );
        let added = |color, under| blended(SpriteBlend::Additive, color, under);
        // The two oldest, azure, added to the sprite behind them.
        checks.pixel(&shot, (22, 24), added(AZURE, SAND));
        checks.pixel(&shot, (21, 25), added(AZURE, SAND));
        // Orange, added to the ground; the youngest, behind the post.
        checks.pixel(&shot, (16, 24), added(ORANGE, DUSK));
        checks.pixel(&shot, (17, 25), added(ORANGE, DUSK));
        checks.pixel(&shot, (14, 24), BARK);
        checks.pixel(&shot, (15, 25), BARK);
        // Around them: the sprite behind, the ground and the post.
        checks.pixel(&shot, (21, 23), SAND);
        checks.pixel(&shot, (24, 24), SAND);
        checks.pixel(&shot, (18, 24), DUSK);
        checks.pixel(&shot, (12, 24), DUSK);
        checks.pixel(&shot, (14, 27), BARK);
        // In layer 1: the still particle, azure at twice its size, over the
        // leaves at its depth.
        checks.pixel(&shot, (38, 8), AZURE);
        checks.pixel(&shot, (41, 11), AZURE);
        checks.pixel(&shot, (37, 7), LEAVES);
        checks.pixel(&shot, (42, 9), LEAVES);
        checks.pixel(&shot, (40, 12), LEAVES);
        shot
    }
}

/// A frame over a ground of `back`, `size` from (0, 0), at its fixed depth
/// 0: the strips, y-sorted, go over it.
fn strip_frame(stage: &mut Stage, back: [u8; 4], size: UVec2) -> RenderFrame {
    let ground = stage.image("ground.qoi", 1, 1, &[back]);
    let mut frame = RenderFrame::new();
    frame.camera = Camera2D {
        position: size.as_vec2() * 0.5,
        ..Camera2D::default()
    };
    let mut sprite = SpriteDraw::new(ground, Vec2::ZERO, size.as_vec2());
    sprite.pivot = Vec2::ZERO;
    sprite.sort = SortMode::Fixed(0);
    frame.sprites.push(sprite);
    frame
}

/// A point of a strip, white.
fn strip_point(x: f32, y: f32, width: f32, u: f32) -> StripPoint {
    StripPoint::new(Vec2::new(x, y), width, Color::WHITE, u)
}

scene! {
    /// Strips' joins, each strip of a texture of one color, its points
    /// moved together so that the first is on a pixel's center: a yellow
    /// right angle 5 wide, mitered; a cyan zigzag 3 wide, mitered at each
    /// 90° turn; a red V 5 wide, too sharp for the miter limit, beveled; a
    /// white line narrowing from 7 to 1; and, top right, an orange and
    /// azure texture repeated each 4 pixels along a strip 5 wide.
    fn strip_joins(stage: UVec2::new(96, 64), checks) {
        let size = UVec2::new(96, 64);
        let yellow = stage.image("yellow.qoi", 1, 1, &[YELLOW]);
        let cyan = stage.image("cyan.qoi", 1, 1, &[CYAN]);
        let red = stage.image("red.qoi", 1, 1, &[RED]);
        let white = stage.image("white.qoi", 1, 1, &[INK]);
        let stripes = stage.image("stripes.qoi", 2, 1, &[ORANGE, AZURE]);
        let mut frame = strip_frame(stage, DUSK, size);
        stage.finish();

        let line = |points: &[(f32, f32)], width: f32| -> Vec<StripPoint> {
            points.iter().map(|&(x, y)| strip_point(x, y, width, 0.0)).collect()
        };
        frame.strips.push(StripDraw::new(yellow), &line(&[(6.0, 10.0), (30.0, 10.0), (30.0, 34.0)], 5.0));
        frame.strips.push(
            StripDraw::new(cyan),
            &line(&[(40.0, 34.0), (52.0, 22.0), (64.0, 34.0), (76.0, 22.0)], 3.0),
        );
        frame.strips.push(StripDraw::new(red), &line(&[(6.0, 44.0), (40.0, 50.0), (6.0, 56.0)], 5.0));
        frame.strips.push(
            StripDraw::new(white),
            &[strip_point(50.0, 44.0, 7.0, 0.0), strip_point(90.0, 44.0, 1.0, 1.0)],
        );
        // `u` an eighth at the start, so each pixel's center is in a
        // texel's middle: 4 pixels a unit of `u`, 2 a texel.
        let mut repeat = StripDraw::new(stripes);
        repeat.fill = StripFill::Repeat;
        frame.strips.push(
            repeat,
            &[
                strip_point(60.0, 8.0, 5.0, 0.125),
                strip_point(92.0, 8.0, 5.0, 8.125),
            ],
        );

        let (shot, stats) = shoot_counting(stage, &frame, size);
        checks.that(
            (stats.strips, stats.batches, stats.skipped) == (5, 6, 0),
            &format!("the ground and five strips, a draw each: {stats:?}"),
        );
        // The right angle: rows 8 to 12 and columns 28 to 32, and the
        // corner filled to its tip, which a bevel would cut.
        checks.pixel(&shot, (20, 8), YELLOW);
        checks.pixel(&shot, (20, 12), YELLOW);
        checks.pixel(&shot, (20, 7), DUSK);
        checks.pixel(&shot, (20, 13), DUSK);
        checks.pixel(&shot, (28, 20), YELLOW);
        checks.pixel(&shot, (32, 20), YELLOW);
        checks.pixel(&shot, (33, 20), DUSK);
        checks.pixel(&shot, (32, 8), YELLOW);
        checks.pixel(&shot, (27, 14), DUSK);
        // The zigzag: on its middle, beside it, and in its first miter's
        // tip, which a bevel would cut.
        checks.pixel(&shot, (46, 28), CYAN);
        checks.pixel(&shot, (43, 28), DUSK);
        checks.pixel(&shot, (52, 20), CYAN);
        // The V: beveled at x 40.9, where a miter would reach 54.9.
        checks.pixel(&shot, (39, 50), RED);
        checks.pixel(&shot, (41, 50), DUSK);
        checks.pixel(&shot, (20, 47), RED);
        checks.pixel(&shot, (20, 50), DUSK);
        // The narrowing line: 7 rows at its start, 1 near its end.
        checks.pixel(&shot, (51, 41), INK);
        checks.pixel(&shot, (51, 47), INK);
        checks.pixel(&shot, (51, 40), DUSK);
        checks.pixel(&shot, (88, 44), INK);
        checks.pixel(&shot, (88, 43), DUSK);
        checks.pixel(&shot, (88, 45), DUSK);
        // The stripes: 2 pixels a texel along it.
        checks.pixel(&shot, (64, 8), ORANGE);
        checks.pixel(&shot, (65, 8), ORANGE);
        checks.pixel(&shot, (66, 8), AZURE);
        checks.pixel(&shot, (67, 8), AZURE);
        checks.pixel(&shot, (68, 8), ORANGE);
        shot
    }
}

scene! {
    /// Lines 1 pixel wide at zoom 1, white over gray, the camera a
    /// fraction off the pixel grid: across, down, at 45°, at a slope of
    /// 1 in 3, and one whose points are off the grid by fractions, each a
    /// row or column of whole pixels; a rectangle's outline inside its
    /// edges; a line that turns a right angle; and a line 3 wide.
    fn strip_thin_lines(stage: UVec2::new(64, 48), checks) {
        let size = UVec2::new(64, 48);
        let white = stage.image("white.qoi", 1, 1, &[INK]);
        let mut frame = strip_frame(stage, DARK, size);
        stage.finish();
        frame.camera.position += Vec2::new(0.3, 0.4);

        let draw = StripDraw::new(white);
        let line = |from: (f32, f32), to: (f32, f32), width: f32| StripShape::Line {
            from: Vec2::new(from.0, from.1),
            to: Vec2::new(to.0, to.1),
            width,
            color: Color::WHITE,
        };
        frame.strips.shape(draw, line((4.0, 4.0), (28.0, 4.0), 1.0));
        frame.strips.shape(draw, line((4.0, 8.0), (4.0, 28.0), 1.0));
        frame.strips.shape(draw, line((10.3, 9.0), (28.3, 9.0), 1.0));
        frame.strips.shape(draw, line((34.0, 4.0), (50.0, 20.0), 1.0));
        frame.strips.shape(draw, line((34.0, 28.0), (61.0, 37.0), 1.0));
        frame.strips.shape(
            draw,
            StripShape::Rect {
                rect: Rect::new(Vec2::new(8.0, 32.0), Vec2::new(28.0, 44.0)),
                width: 1.0,
                color: Color::WHITE,
            },
        );
        let corner = [Vec2::new(34.0, 40.0), Vec2::new(46.0, 40.0), Vec2::new(46.0, 45.0)];
        frame.strips.shape(
            draw,
            StripShape::Polyline {
                points: &corner,
                width: 1.0,
                color: Color::WHITE,
            },
        );
        frame.strips.shape(draw, line((52.0, 42.0), (62.0, 42.0), 3.0));

        let (shot, stats) = shoot_counting(stage, &frame, size);
        checks.that(
            (stats.strips, stats.batches) == (8, 2),
            &format!("the ground, then the eight strips in one draw: {stats:?}"),
        );
        // Across and down.
        checks.pixel(&shot, (10, 4), INK);
        checks.pixel(&shot, (10, 3), DARK);
        checks.pixel(&shot, (10, 5), DARK);
        checks.pixel(&shot, (4, 15), INK);
        checks.pixel(&shot, (3, 15), DARK);
        checks.pixel(&shot, (5, 15), DARK);
        // Off the grid, from y 9: moved onto row 9 whole.
        checks.pixel(&shot, (15, 9), INK);
        checks.pixel(&shot, (15, 8), DARK);
        checks.pixel(&shot, (15, 10), DARK);
        // At 45°, one pixel a row.
        checks.pixel(&shot, (40, 10), INK);
        checks.pixel(&shot, (39, 10), DARK);
        checks.pixel(&shot, (41, 10), DARK);
        // At 1 in 3, one pixel a column.
        checks.pixel(&shot, (37, 29), INK);
        checks.pixel(&shot, (37, 28), DARK);
        checks.pixel(&shot, (37, 30), DARK);
        checks.pixel(&shot, (35, 28), INK);
        checks.pixel(&shot, (35, 29), DARK);
        // The outline, its corners and edges inside the rectangle.
        checks.pixel(&shot, (8, 32), INK);
        checks.pixel(&shot, (27, 43), INK);
        checks.pixel(&shot, (15, 32), INK);
        checks.pixel(&shot, (8, 38), INK);
        checks.pixel(&shot, (9, 33), DARK);
        checks.pixel(&shot, (15, 33), DARK);
        checks.pixel(&shot, (7, 31), DARK);
        checks.pixel(&shot, (28, 38), DARK);
        // The right angle, its corner filled and nothing inside it.
        checks.pixel(&shot, (40, 40), INK);
        checks.pixel(&shot, (46, 40), INK);
        checks.pixel(&shot, (46, 43), INK);
        checks.pixel(&shot, (47, 40), DARK);
        checks.pixel(&shot, (45, 41), DARK);
        // 3 wide: rows 41 to 43.
        checks.pixel(&shot, (56, 41), INK);
        checks.pixel(&shot, (56, 43), INK);
        checks.pixel(&shot, (56, 40), DARK);
        checks.pixel(&shot, (56, 44), DARK);
        shot
    }
}

scene! {
    /// Curves and fills: a white circle 1 wide and a cyan one 3 wide,
    /// their first points, at angle 0, on a pixel's center; a quarter arc
    /// 5 wide, clockwise from angle 0, with red, yellow, green and azure
    /// stretched along it; a green ring; an azure sector over the upper
    /// half of its circle; a red hexagon; a yellow rectangle's outline 3
    /// wide; and in the UI, at the top right, a white disc.
    fn strip_arcs(stage: UVec2::new(96, 64), checks) {
        let size = UVec2::new(96, 64);
        let white = stage.image("white.qoi", 1, 1, &[INK]);
        let cyan = stage.image("cyan.qoi", 1, 1, &[CYAN]);
        let red = stage.image("red.qoi", 1, 1, &[RED]);
        let yellow = stage.image("yellow.qoi", 1, 1, &[YELLOW]);
        let green = stage.image("green.qoi", 1, 1, &[LEAVES]);
        let azure = stage.image("azure.qoi", 1, 1, &[AZURE]);
        let bands = stage.image("bands.qoi", 4, 1, &[RED, YELLOW, LEAVES, AZURE]);
        let mut frame = strip_frame(stage, DUSK, size);
        stage.finish();
        let c = Color::WHITE;

        let circle = |center: (f32, f32), radius, width| StripShape::Circle {
            center: Vec2::new(center.0, center.1),
            radius,
            width,
            color: c,
        };
        frame.strips.shape(StripDraw::new(white), circle((14.0, 14.0), 10.0, 1.0));
        frame.strips.shape(StripDraw::new(cyan), circle((40.0, 14.0), 8.0, 3.0));
        frame.strips.shape(
            StripDraw::new(bands),
            StripShape::Arc {
                center: Vec2::new(70.0, 26.0),
                radius: 16.0,
                start: 0.0,
                end: std::f32::consts::FRAC_PI_2,
                width: 5.0,
                color: c,
            },
        );
        frame.strips.shape(
            StripDraw::new(green),
            StripShape::Ring {
                center: Vec2::new(14.0, 46.0),
                inner: 5.0,
                outer: 9.0,
                color: c,
            },
        );
        frame.strips.shape(
            StripDraw::new(azure),
            StripShape::Sector {
                center: Vec2::new(40.0, 46.0),
                radius: 12.0,
                start: std::f32::consts::PI,
                end: std::f32::consts::TAU,
                color: c,
            },
        );
        let hexagon = [
            Vec2::new(60.0, 50.0),
            Vec2::new(68.0, 50.0),
            Vec2::new(72.0, 55.0),
            Vec2::new(68.0, 60.0),
            Vec2::new(60.0, 60.0),
            Vec2::new(56.0, 55.0),
        ];
        frame.strips.shape(
            StripDraw::new(red),
            StripShape::Convex {
                points: &hexagon,
                color: c,
            },
        );
        frame.strips.shape(
            StripDraw::new(yellow),
            StripShape::Rect {
                rect: Rect::new(Vec2::new(78.0, 46.0), Vec2::new(94.0, 62.0)),
                width: 3.0,
                color: c,
            },
        );
        frame.ui.shape(
            StripDraw::new(white),
            StripShape::Ring {
                center: Vec2::new(88.0, 8.0),
                inner: 0.0,
                outer: 5.0,
                color: c,
            },
        );

        let (shot, stats) = shoot_counting(stage, &frame, size);
        checks.that(
            (stats.strips, stats.batches, stats.ui_strips, stats.ui_batches) == (7, 8, 1, 1),
            &format!("the ground and seven strips, a draw each, and the UI's: {stats:?}"),
        );
        // The thin circle, about (14.5, 14.5): 9.5 to 10.5 from it.
        checks.pixel(&shot, (14, 4), INK);
        checks.pixel(&shot, (24, 14), INK);
        checks.pixel(&shot, (14, 24), INK);
        checks.pixel(&shot, (21, 7), INK);
        checks.pixel(&shot, (14, 6), DUSK);
        checks.pixel(&shot, (14, 14), DUSK);
        // The thick one, about (40.5, 14.5): 6.5 to 9.5.
        checks.pixel(&shot, (40, 6), CYAN);
        checks.pixel(&shot, (48, 14), CYAN);
        checks.pixel(&shot, (40, 9), DUSK);
        checks.pixel(&shot, (40, 14), DUSK);
        // The arc about (70.5, 26.5), red at its start and azure at its end,
        // cut square across x 70.5.
        checks.pixel(&shot, (86, 29), RED);
        checks.pixel(&shot, (73, 42), AZURE);
        checks.pixel(&shot, (71, 42), AZURE);
        checks.pixel(&shot, (69, 42), DUSK);
        checks.pixel(&shot, (80, 30), DUSK);
        // The ring, about (14, 46): its hole, its band, and outside it.
        checks.pixel(&shot, (14, 46), DUSK);
        checks.pixel(&shot, (14, 38), LEAVES);
        checks.pixel(&shot, (22, 46), LEAVES);
        checks.pixel(&shot, (24, 46), DUSK);
        // The sector above (40, 46), and nothing below.
        checks.pixel(&shot, (40, 40), AZURE);
        checks.pixel(&shot, (30, 44), AZURE);
        checks.pixel(&shot, (40, 50), DUSK);
        checks.pixel(&shot, (40, 33), DUSK);
        // The hexagon, its corner cut.
        checks.pixel(&shot, (64, 55), RED);
        checks.pixel(&shot, (70, 55), RED);
        checks.pixel(&shot, (57, 51), DUSK);
        // The outline, 3 wide inside its edges.
        checks.pixel(&shot, (78, 46), YELLOW);
        checks.pixel(&shot, (80, 48), YELLOW);
        checks.pixel(&shot, (86, 47), YELLOW);
        checks.pixel(&shot, (93, 61), YELLOW);
        checks.pixel(&shot, (81, 49), DUSK);
        checks.pixel(&shot, (86, 50), DUSK);
        // The UI's disc.
        checks.pixel(&shot, (88, 8), INK);
        checks.pixel(&shot, (88, 4), INK);
        checks.pixel(&shot, (88, 2), DUSK);
        shot
    }
}
