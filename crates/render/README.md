# nadir-render

The 2D renderer of the Nadir engine: y-sorted, batched sprites, tile layers
drawn in chunks, bitmap text, a pixel-perfect camera, a UI drawn at the
window's resolution, and the texture, atlas and font assets, drawn with
[nadir-gfx](https://crates.io/crates/nadir-gfx).

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine for
top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games use it through
[nadir_engine](https://crates.io/crates/nadir_engine), which re-exports it
as `nadir::render`; depend on it directly to use it on its own. In a game
of the engine, `App` makes the `Renderer` and draws each frame, the
entities' sprites fill the frame's `RenderFrame`, and the game's tile
layers are the world resource `TileLayers`.

## Status

Version 0.5: the API will change before 1.0.

Built:

- sprites, sorted by layer and then by the y of their pivot (their feet,
  by default) or a fixed depth, and drawn in instanced batches by texture;
- mirrored and rotated sprites, tinted in linear light;
- blend modes for sprites, texts and the UI: painted over (alpha), light
  added (additive) for glows, or darkened (multiply) for shadows, which a
  texel's alpha weighs;
- tile layers of square cells, drawn in chunks of 32 × 32 cells, only those
  in view, with animated and mirrored tiles, among the sprites at a layer
  and depth of their own;
- pixel-perfect mode: the world drawn into an image of a fixed virtual
  resolution, scaled up into the window by a whole factor, with bars
  around it, and the mapping between screen and world for the mouse;
- culling: the box round a sprite's quad (`SpriteDraw::bounds`) and the
  camera's view grown by half a pixel (`Camera2D::cull_rect`), which the
  renderer uses to leave out the glyphs of the world's texts out of view,
  and which a game, or the engine's facade, uses to skip its sprites;
- the `Texture` asset, a QOI file uploaded to the GPU, and the `Atlas`
  asset, a cooked atlas's sprites, with their frames, clips, and named
  points and shapes;
- bitmap text in the world: the `Font` asset, a cooked BMFont whose glyphs
  are frames of an atlas; layout with wrapping, alignment, kerning and a
  color markup; the glyphs as a mask in the text's color or in their own
  colors; and a fallback glyph for a character a font lacks;
- a UI of sprites, texts and strips drawn on the window after the world,
  in the order they are pushed: in pixel UI, the virtual image's pixels scaled
  with the world, or at a free scale of the window's pixels, each with a
  clip, and the mapping from the pointer to UI units;
- a program rebuilt from new GLSL sources while the game runs, the one it
  had kept when they do not compile or do not declare its interface, and
  textures reloaded behind their handles drawn from the next frame;
- the GPU's time over each of its passes, when asked for, read back two frames
  later so that it never waits for the GPU;
- particle pools: one emitter's particles, from its cooked emitter file,
  kept in arrays of a fixed size (20,000 particles at most, in all pools),
  made at its rate and in its bursts, moved, and packed into sprite
  instances that share their emitter's one sort key, at which the
  renderer draws them among the frame's sprites, with the box round a
  pool's particles for culling it;
- world views: up to four more cameras a frame, each drawing the layers it
  is given into an image that the UI shows, for minimaps, radars and
  previews, and only while the UI shows it;
- strips, for beams, trails and outlines: runs of points, each with a
  width, a color and a place along a texture, drawn as bands mitered where
  they turn, with a texture region stretched or repeated along them, in
  any blend mode, a run of one texture and mode in one draw; and the
  shapes built on them: lines, polylines, circles, arcs, rectangle
  outlines, convex polygons, rings and sectors, each moved whole onto the
  pixel grid so that a line 1 pixel wide stays 1 pixel wide.

Not yet:

- a debug draw list (the engine's debug overlays are UI strips, M14.5);
- post effects, camera rotation, and the smooth-camera and
  native-resolution modes;
- the Metal shaders (M10.3).

## Usage

```toml
[dependencies]
nadir-render = "0.5"
nadir-gfx = "0.5"
nadir-assets = "0.5"
nadir-core = "0.5"
```

The renderer draws with a `nadir_gfx::Device`, finds textures in a
`nadir_assets::AssetServer`, and takes `nadir-core`'s math and color types.
This draws one sprite into a render target on an offscreen device:

```rust,no_run
use nadir_assets::{AssetServer, FinalizeCtx, OnFailure};
use nadir_core::{Color, UVec2, Vec2};
use nadir_gfx::{Device, TextureFormat};
use nadir_render::{
    Output, RenderConfig, RenderFrame, Renderer, SpriteDraw, Texture, TileLayers,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut device = Device::new_headless()?;
    let mut renderer = Renderer::new(
        &mut device,
        &RenderConfig {
            virtual_resolution: UVec2::new(320, 180),
        },
    )?;

    // A texture is a QOI file: read on a worker thread, then made on the
    // device.
    let mut assets = AssetServer::new("assets", OnFailure::Placeholder);
    let hero = assets.load::<Texture>("sprites/hero.qoi");
    assets.finish_all_loads(&mut FinalizeCtx::new().with(&mut device));

    let mut frame = RenderFrame::new();
    frame.clear = Color::rgb(30, 30, 46);
    // 16 × 16 world units, with its feet at (0, 8).
    frame.sprites.push(SpriteDraw::new(hero, Vec2::new(0.0, 8.0), Vec2::splat(16.0)));

    // An output four times the virtual resolution.
    let size = UVec2::new(1280, 720);
    let target = device.create_render_target(size, TextureFormat::Rgba8Srgb)?;
    device.begin_offscreen_frame()?;
    let output = Output {
        target: target.into(),
        size,
    };
    let stats = renderer.render(&mut device, &assets, &TileLayers::new(), &frame, output)?;
    device.end_offscreen_frame()?;
    assert_eq!(stats.sprites, 1);
    Ok(())
}
```

A tile layer is a grid of cells, each empty or a tile of its tile set. The
renderer draws the layers a frame names, from the `TileLayers` it is given:

```rust
use nadir_assets::Handle;
use nadir_core::{IVec2, UVec2, Vec2};
use nadir_render::{RenderFrame, Texture, Tile, TileLayer, TileLayerDraw, TileLayers, TileSet};

/// A field of 64 × 64 grass tiles, 16 world units a side, with one
/// animated tile: tiles 8 to 11 of the tile set, a quarter second each.
fn add_field(tiles: &mut TileLayers, texture: Handle<Texture>) -> Handle<TileLayer> {
    let tileset = TileSet {
        texture,
        columns: 8,
        rows: 8,
    };
    let mut field = TileLayer::new(tileset, UVec2::new(64, 64), 16.0, Vec2::ZERO);
    for y in 0..64 {
        for x in 0..64 {
            field.set(IVec2::new(x, y), Some(Tile::new(0)));
        }
    }
    field.set(IVec2::new(10, 10), Some(Tile::animated(8, 4, 250)));
    tiles.add(field)
}

/// Draws the field in layer 0, behind every sprite there.
fn draw_field(frame: &mut RenderFrame, field: Handle<TileLayer>) {
    frame.tile_layers.push(TileLayerDraw::new(field));
}
```

## Features

`headless-test` builds the crate's own tests that draw on an offscreen
OpenGL context, for the workspace's CI. A user does not need it.

## Platforms

The renderer draws wherever `nadir-gfx` has a device: on Linux and Windows
today. On macOS there is no OpenGL context yet (roadmap M2.7), so no device
to draw with. Everything that needs no GPU, such as the frame,
the tile layers, the atlas and the `SpriteBatcher`, works on all three.

## Documentation

- API reference: https://docs.rs/nadir-render
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/render.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
