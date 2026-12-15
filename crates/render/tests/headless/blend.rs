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

//! Blend modes on a GPU: each mode worked out in linear light with the
//! texel's alpha, for sprites, texts and the UI, and the batches the modes
//! take.

use nadir_assets::Handle;
use nadir_core::{Color, UVec2, Vec2};
use nadir_render::{
    Camera2D, GlyphMode, RenderFrame, SortMode, SpriteBlend, SpriteDraw, TextDraw, Texture,
};

use crate::common::{Art, Stage, blended, near};

/// The background: three channels apart, none at either end.
const BACK: [u8; 4] = [96, 160, 224, 255];

const MODES: [SpriteBlend; 3] = [
    SpriteBlend::Alpha,
    SpriteBlend::Additive,
    SpriteBlend::Multiply,
];

/// A glyph 2 × 2, all white.
const BLOCK: Art = Art {
    id: 'b',
    rows: &["##", "##"],
    offset: (0, 0),
    advance: 3,
};

/// A frame whose camera shows the world from (0, 0) at the top left of a
/// view of `size`, over `back` from corner to corner.
fn frame(size: UVec2, back: Handle<Texture>) -> RenderFrame {
    let mut frame = RenderFrame::new();
    frame.camera = Camera2D {
        position: size.as_vec2() * 0.5,
        ..Camera2D::default()
    };
    let mut ground = rect(back, 0.0, 0.0, size.x as f32, size.y as f32);
    ground.sort = SortMode::Fixed(0);
    frame.sprites.push(ground);
    frame
}

/// A sprite of all of `texture`, its top-left corner at `(x, y)`, `w` × `h`,
/// in front of the background.
fn rect(texture: Handle<Texture>, x: f32, y: f32, w: f32, h: f32) -> SpriteDraw {
    let mut sprite = SpriteDraw::new(texture, Vec2::new(x, y), Vec2::new(w, h));
    sprite.pivot = Vec2::ZERO;
    sprite.sort = SortMode::Fixed(1);
    sprite
}

#[test]
fn each_mode_blends_in_linear_light_by_the_texel_s_alpha() {
    // A row a mode, a column an alpha: none, half and whole, of one color.
    let size = UVec2::new(6, 6);
    let Some(mut stage) = Stage::new("blend_math", size) else {
        return;
    };
    let back = stage.image("back.qoi", 1, 1, &[BACK]);
    let alphas = [0, 128, 255];
    let colors = alphas.map(|alpha| [255, 128, 32, alpha]);
    let spots = colors.map(|texel| {
        let name = format!("spot_{}.qoi", texel[3]);
        stage.image(&name, 1, 1, &[texel])
    });
    stage.finish();
    let mut frame = frame(size, back);
    for (row, blend) in (0u8..).zip(MODES) {
        for (column, &spot) in (0u8..).zip(&spots) {
            let (x, y) = (f32::from(column) * 2.0, f32::from(row) * 2.0);
            frame.sprites.push(SpriteDraw {
                blend,
                ..rect(spot, x, y, 2.0, 2.0)
            });
        }
    }
    let (stats, pixels) = stage.draw(&frame, size);
    for (row, blend) in MODES.into_iter().enumerate() {
        for (column, texel) in colors.into_iter().enumerate() {
            let found = pixels[(row * 2 + 1) * 6 + column * 2 + 1];
            let expected = blended(blend, texel, BACK);
            assert!(
                near(found, expected, 2),
                "{blend:?}, alpha {}: {found:?}, not {expected:?}",
                texel[3]
            );
        }
    }
    // A transparent texel leaves the background in every mode.
    for row in 0..3 {
        assert!(near(pixels[row * 2 * 6], BACK, 1), "row {row}");
    }
    assert_eq!((stats.sprites, stats.batches), (10, 1 + 9));
}

#[test]
fn a_batch_breaks_where_the_mode_changes_and_holds_while_it_does_not() {
    let size = UVec2::new(8, 8);
    let Some(mut stage) = Stage::new("blend_batches", size) else {
        return;
    };
    let back = stage.image("back.qoi", 1, 1, &[BACK]);
    let spot = stage.image("spot.qoi", 1, 1, &[[255, 128, 32, 255]]);
    stage.finish();
    let batches = |stage: &mut Stage, modes: &[SpriteBlend]| {
        let mut frame = frame(size, back);
        for (y, &blend) in (0u8..).zip(modes) {
            let mut sprite = SpriteDraw::new(spot, Vec2::new(4.0, f32::from(y) + 1.0), Vec2::ONE);
            sprite.blend = blend;
            frame.sprites.push(sprite);
        }
        let (stats, _) = stage.draw(&frame, size);
        assert_eq!(stats.sprites as usize, modes.len() + 1);
        // The background is a batch of its own.
        stats.batches - 1
    };
    use SpriteBlend::{Additive, Alpha, Multiply};
    // Down the screen, one texture: a batch a run of one mode.
    let alternating = [Alpha, Additive, Alpha, Multiply, Additive, Multiply];
    assert_eq!(batches(&mut stage, &alternating), 6);
    let runs = [Alpha, Alpha, Additive, Additive, Multiply, Multiply];
    assert_eq!(batches(&mut stage, &runs), 3);
    assert_eq!(batches(&mut stage, &[Additive; 6]), 1);
}

#[test]
fn texts_and_the_ui_blend_in_their_own_modes() {
    let size = UVec2::new(16, 4);
    let Some(mut stage) = Stage::new("blend_texts_ui", size) else {
        return;
    };
    let font = stage.font("block", 2, &[BLOCK], 'b', &[]);
    let back = stage.image("back.qoi", 1, 1, &[BACK]);
    let half = [255, 128, 32, 128];
    let spot = stage.image("half.qoi", 1, 1, &[half]);
    stage.finish();
    let mut frame = frame(size, back);
    // In the world: a mask in light added, and a text of its glyphs' own
    // colors, white, darkening.
    let mut glow = TextDraw::new(font, Vec2::new(1.0, 1.0));
    glow.color = Color::rgb(64, 128, 0);
    glow.blend = SpriteBlend::Additive;
    frame.texts.push(glow, "b");
    let mut shade = TextDraw::new(font, Vec2::new(5.0, 1.0));
    shade.color = Color::rgb(255, 128, 64);
    shade.glyphs = GlyphMode::Rgba;
    shade.blend = SpriteBlend::Multiply;
    frame.texts.push(shade, "b");
    // In the UI, over the scaled image: a half-transparent sprite in light
    // added, and a mask darkening.
    frame.ui.sprite(SpriteDraw {
        blend: SpriteBlend::Additive,
        ..rect(spot, 9.0, 1.0, 2.0, 2.0)
    });
    let mut label = TextDraw::new(font, Vec2::new(13.0, 1.0));
    label.color = Color::rgb(0, 255, 128);
    label.blend = SpriteBlend::Multiply;
    frame.ui.text(label, "b");
    let (stats, pixels) = stage.draw(&frame, size);
    let at = |x: usize| pixels[2 * 16 + x];
    let checks = [
        (1, blended(SpriteBlend::Additive, [64, 128, 0, 255], BACK)),
        (5, blended(SpriteBlend::Multiply, [255, 128, 64, 255], BACK)),
        (9, blended(SpriteBlend::Additive, half, BACK)),
        (13, blended(SpriteBlend::Multiply, [0, 255, 128, 255], BACK)),
    ];
    for (x, expected) in checks {
        assert!(
            near(at(x), expected, 2),
            "x {x}: {:?}, not {expected:?}",
            at(x)
        );
    }
    // Between them, the background.
    for x in [3, 7, 11, 15] {
        assert!(near(at(x), BACK, 1), "x {x}: {:?}", at(x));
    }
    assert_eq!(
        (
            stats.glyphs,
            stats.batches,
            stats.ui_glyphs,
            stats.ui_batches
        ),
        (2, 3, 1, 2),
        "a draw a mode and program"
    );
}
