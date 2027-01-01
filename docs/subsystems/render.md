# Subsystem: `nadir-render`

The 2D renderer, built on `nadir-gfx`. It is ECS-agnostic: it consumes a
`RenderFrame` and knows nothing about entities.

## Responsibilities

- Sprite batching with instancing; sort keys including y-sort.
- Tilemap chunks: build, cull, animate.
- The camera; virtual resolution with integer upscaling.
- Bitmap text: layout and rendering.
- Strips and vector shapes: lines, curves and fills (M14.4).
- Debug draw: lines, rects, circles.
- A fixed pass list: world → (lights, later) → post → upscale → UI → debug.
- The texture, atlas and font asset types, and their loaders, registered with
  `nadir-assets`.
  - `Texture` (M3.2) is a QOI file uploaded by `finalize`, which needs the
    `gfx::Device` in the `FinalizeCtx`. An sRGB QOI becomes `Rgba8Srgb`,
    and a linear one `Rgba8`.
  - Its placeholder is an 8×8 checker of single texels, magenta and black,
    with magenta in the top-left corner.
  - Its GPU tests use `Device::new_headless`, behind render's
    `headless-test` feature.

## Built so far

- M3.2: the `Texture` asset.
- M3.3: the `Renderer` for sprites, in pixel-perfect mode:
  - the `sprite` and `blit` programs, with a GLSL parity test
  - instance packing, sort keys and batching
  - `Camera2D`, the integer upscale with its letterbox, and
    `screen_to_world` and `world_to_screen`
  - golden scenes: `y_sort`, and `upscale_320x180`, `upscale_300x200` and
    `upscale_333x147`
- M4.5: tile layers (ADR-0023), in "Tilemaps" below:
  - `TileSet`, `Tile`, `TileLayer`, the `TileLayers` store and
    `TileLayerDraw`
  - the `tile_chunk` program, the chunk cache, culling, animated and
    flipped tiles, and tile layers ordered among the sprites
  - golden scenes: `tile_layers`, `animated_tiles_0ms` and
    `animated_tiles_350ms`
- M5.5: the `Atlas` asset, a cooked atlas's regions (ADR-0033), below
- M5.6: the atlas's clips, and flips about the pivot (ADR-0035), below
- M5.16: a program rebuilt from new sources, and a texture reloaded behind
  its handle drawn (ADR-0042), in "Reloading" below
- M7.2: bitmap text in the world (ADR-0054), in "Text" below: the `Font`
  asset, layout, the `text` program, the fallback, and the golden scene
  `text_alignment`
- M7.3: the UI pass (ADR-0055), in "The UI pass" below: `UiList`,
  `UiView`, `UiScale`, `UiSpace`, and the golden scene `ui_pass`
- M7.8: the GPU's time over the two passes (ADR-0060), in "GPU timings"
  below: `Renderer::set_gpu_timing`, `gpu_times` and `GpuTimes`
- M13.5: blend modes per sprite, text and UI quad (ADR-0118), in "Blend
  modes" below: `SpriteBlend`, three pipelines each for the sprite and
  text programs, and the golden scene `blend_modes`
- M14.2: particle pools (ADR-0122), in "Particles" below: `ParticlePool`,
  `ParticleClip`, `ParticleFrame`, `EmitterPlace`, `ParticleRun` and
  `MAX_PARTICLES`
- M14.3: drawing the particle pools' runs (ADR-0123), in "Particles"
  below: `RenderFrame::particles`, `ParticleList`, `ParticleRun::y`,
  `ParticlePool::restart` and `bounds`, `FrameStats::particles`, and the
  golden scene `particle_burst`
- M14.4: strips and vector shapes (ADR-0124), in "Strips and vector
  shapes" below: `StripList`, `StripPoint`, `StripDraw`, `StripFill`,
  `StripShape`, `StripVertex`, `STRIP_MITER_LIMIT`, `RenderFrame::strips`,
  `UiList::strip` and `shape`, the `strip` program,
  `FrameStats::strips` and `ui_strips`, and the golden scenes
  `strip_joins`, `strip_thin_lines` and `strip_arcs`
- M14.5: `WorldToScreen`, which maps world points onto an output with no
  renderer (ADR-0125), for the facade's debug drawing, which now draws
  with strips, as do its trails ("Debug draw" and "Strips and vector
  shapes" below)
- M15.5: world views (ADR-0132), in "Views inside the UI" below:
  `RenderFrame::views`, `WorldView`, `WorldViews`, `ViewSlot`,
  `ViewLayers`, `MAX_WORLD_VIEWS`, `UiList::view_image`, `ViewImage`,
  `RenderFrame::culling`, `WorldCulling`, `GpuTimes::views`, and
  `FrameStats::views`, `view_draws` and `ui_views`
- Not built yet:
  - render's own debug draw, and post-processing (M19.1, M19.2)
  - the smooth-camera mode, and the native-resolution mode (M18.6)
  - the Metal sources (M10.3)
  - planned for the space fleet milestones (ADR-0104), in a section
    below: lighting (M19.3, M19.4)

```rust
impl Renderer {
    pub fn new(device: &mut Device, config: &RenderConfig) -> Result<Self, RenderError>;
    /// Inside a device frame: the world pass into the virtual image, each world
    /// view the UI shows into its image (M15.5), then the blit into `output` (the window, or a render target; Rgba8Srgb).
    pub fn render(&mut self, device: &mut Device, assets: &AssetServer, tiles: &TileLayers,
                  frame: &RenderFrame, output: Output) -> Result<FrameStats, RenderError>;
    pub fn reload_program(&mut self, device: &mut Device, program: Program,
                          source: ShaderSource<'_>) -> Result<(), RenderError>;  // "Reloading"
    pub fn upscale(&self, output_size: UVec2) -> Upscale;          // factor + where the image lands
    pub fn ui_space(&self, scale: UiScale, output_size: UVec2) -> UiSpace;  // M7.3: where the UI lands
    pub fn screen_to_world(&self, camera: &Camera2D, output_size: UVec2, screen: Vec2) -> Vec2;
    pub fn world_to_screen(&self, camera: &Camera2D, output_size: UVec2, world: Vec2) -> Vec2;
    pub fn set_gpu_timing(&mut self, on: bool);                    // M7.8: off at first
    pub fn gpu_timing(&self) -> bool;
    pub fn gpu_times(&self) -> &[GpuTimes];                         // read back by the last render, oldest first
}
#[non_exhaustive] pub struct GpuTimes { pub renders_ago: u32, pub world: Duration,
                        pub views: [Option<Duration>; MAX_WORLD_VIEWS],          // M15.5: by slot
                        pub output: Duration }                                   // total()
pub struct Output { pub target: PassTarget, pub size: UVec2 }      // the caller knows the window's size
pub struct FrameStats { pub sprites: u32, pub skipped: u32, pub batches: u32,
                        pub tiles: u32, pub chunks: u32,
                        pub texts: u32, pub glyphs: u32, pub skipped_texts: u32,  // texts: M7.2
                        pub ui_sprites: u32, pub ui_glyphs: u32, pub ui_texts: u32,
                        pub ui_batches: u32,                                     // the UI: M7.3
                        pub culled_glyphs: u32,                                  // M13.6
                        pub particles: u32,                                      // M14.3
                        pub strips: u32, pub ui_strips: u32,                     // M14.4
                        pub ui_views: u32, pub views: u32, pub view_draws: u32 } // M15.5
```

- Textures are looked up in the `AssetServer`.
  - A sprite whose texture is still loading is not drawn (`skipped`).
  - One whose texture failed draws all of its placeholder, uv 0 to 1,
    whatever its `uv`, when the server shows placeholders. Without them
    (`OnFailure::Nothing`) it is skipped too.
- `RenderFrame` so far has `camera`, `clear`, `sprites`, since M4.5
  `tile_layers` and `time`, since M7.2 `texts`, a `TextList` (ADR-0054),
  and since M7.3 `ui`, a `UiList` (ADR-0055), in place of the planned
  `ui_sprites`, since M14.3 `particles`, a `ParticleList` (ADR-0123), and
  since M14.4 `strips`, a `StripList` (ADR-0124), and since M15.5 `views`,
  a `WorldViews` (ADR-0132). The other fields below
  come with their tasks: it is
  `#[non_exhaustive]` since M7.2, made with `RenderFrame::new`.
  `Camera2D` has no rotation yet.
- **`Atlas`** (M5.5, ADR-0033; clips in M5.6, ADR-0035; points and shapes
  in M17.3, ADR-0135): the asset of a cooked atlas file,
  `atlas/<group>.kbj`, version 3, read with
  `nadir_codec::atlas::parse`
  (`docs/subsystems/assets-and-codecs.md`). It holds data and no GPU
  resource, so `finalize` needs nothing in its context, and a game makes
  it before its window opens with `AssetServer::load_now`. Its page paths
  must be asset paths ending `.qoi`, as written, lowercase. It has no
  placeholder.

  ```rust
  impl Atlas {
      pub fn pages(&self) -> &[AtlasPage];                       // path(), size()
      pub fn page(&self, frame: &AtlasFrame) -> Option<&AtlasPage>;
      pub fn sprite(&self, name: &str) -> Option<&AtlasSprite>;  // by name, binary search
      pub fn sprites(&self) -> &[AtlasSprite];
      pub fn load_pages(&self, server: &mut AssetServer, scope: Scope) -> Vec<Handle<Texture>>;  // by page index
  }
  impl AtlasSprite { name(), frames(), frame(i), pivot() /* untrimmed px; None for a tile set */,
                     tile_size(), tile_set(texture) -> Option<TileSet>,
                     clips() /* an Aseprite export's tags, by name */, clip(name) -> Option<&AtlasClip>,
                     points(), point(name, frame) -> Option<&AtlasPoint>,  // by name and frame, binary search
                     shapes(), shape(name, frame) -> Option<&AtlasShape> }
  impl AtlasPoint { name(), frames() -> RangeInclusive<usize>, position() /* px from the pivot */, angle() }
  impl AtlasShape { name(), frames(), parts() -> &[AtlasShapePart] }
  enum AtlasShapePart { Box { center, half }, Circle { center, radius }, Polygon(Vec<Vec2>) }
  impl AtlasClip { name(), is_looping(), frames() -> &[AtlasClipFrame] /* frame(): index, duration() */ }
  impl AtlasFrame { page(), uv() /* x, y, w, h over the page's size */, size() /* trimmed */,
                    offset(), source_size(), is_empty(), pivot_in(pivot_px) -> Vec2 /* normalized in the trimmed quad */ }
  ```

  - The facade's `Sprite::from_atlas(texture, sprite, frame)` makes a
    sprite of a frame: its trimmed size, its pivot normalized in the
    trimmed quad, so that its pixels land where the untrimmed cell's
    would. The snap below rounds the pivot's offset, so that its `f32`
    rounding cannot move them. A flip mirrors the quad about that pivot,
    so a frame trimmed unevenly mirrors as its cell would.
    `Clips::add_atlas` makes the sprites' clips, each frame placed the
    same way by `ClipFrame::from_atlas`, which `nadir::animate` writes into
    the Sprite with the texture and uv (ADR-0035).
  - The facade's `Collider::from_atlas(sprite, name, frame)` makes a solid
    collider of a shape of one part, and `Hull::from_atlas` one collider for
    each part of a shape. This crate may not depend on `nadir-collision`, so
    the parts are its own types. A polygon is placed by its points, about the
    pivot, so it turns with its entity as the art does; a box or a circle by
    the collider's offset, which does not turn (ADR-0106, ADR-0117). Points
    and shapes are where the art has them: a flipped sprite's are not
    mirrored, and a turned one's points are turned with `Vec2::rotate`.
  - Sprites that share a page share a texture, so at the same feet y their
    order falls to the order they were drawn in, not to their textures'
    handles (see "Sort keys").
- `FrameStats.batches` counts the draws of sprites, of texts' glyphs,
  from M14.3 of runs of particles, and from M14.4 of runs of strips, a
  batch split by a tile layer or a run counting twice; `particles` counts
  the particles drawn, `strips` the strips, and `skipped` those of runs,
  and the strips, whose texture is not ready, with the sprites. `tiles` and `chunks` count
  the tiles and the chunk draws, so a frame's draw calls into the virtual
  image are `batches + chunks`. `texts` counts the texts laid out,
  `glyphs` their glyph quads drawn, and `skipped_texts` the texts not laid
  out; `skipped` counts the glyphs whose page is not ready with the
  sprites. The UI's are apart (M7.3, ADR-0055): `ui_sprites`, `ui_glyphs`,
  `ui_texts` and, from M14.4, `ui_strips`, and `ui_batches` its draws onto
  the output, after the blit; a quad or a strip wholly outside its view's
  clip is in none. The world views' are apart too (M15.5, ADR-0132):
  `views` drawn, `view_draws` their draws and chunks, and `ui_views` the
  images of them on the UI. `skipped` and
  `skipped_texts` count the UI's with the world's. `SpriteBatcher::stats`
  knows no tile layers, texts or UI: its `batches` is before any split,
  and its `tiles`, `chunks`, `texts`, `skipped_texts` and `ui_` counts are
  0.

## Input: `RenderFrame`

The facade's extract stage fills a `RenderFrame` every frame. All of its
`Vec`s are cleared and reused, never reallocated.

```rust
pub struct RenderFrame {
    pub camera: Camera2D,                 // position, zoom, rotation (0 for now), shake offset
    pub clear: Color,
    pub sprites: Vec<SpriteDraw>,         // world-space sprites
    pub tile_layers: Vec<TileLayerDraw>,  // layers in the TileLayers store + layer/depth info
    pub texts: TextList,                  // world space (ADR-0054)
    pub ui: UiList,                       // the UI's sprites, texts and strips, in push order (M7.3, ADR-0055)
    pub particles: ParticleList,          // packed particles and their runs (M14.3, ADR-0123)
    pub strips: StripList,                // strips and shapes, made into vertices as pushed (M14.4, ADR-0124)
    pub views: WorldViews,                // cameras besides `camera`, for the UI to show (M15.5, ADR-0132)
    pub debug: DebugDrawList,             // lines/rects/circles, cleared per frame
    pub post: PostSettings,               // fade, tint, color grade LUT handle (optional)
    pub time: Duration,                   // for animated tiles/shaders (and the facade's clips, ADR-0024); whole ms reach the shader
}

pub struct SpriteDraw {
    pub texture: Handle<Texture>,         // usually an atlas page
    pub uv: Rect,                         // normalized atlas region
    pub position: Vec2,                   // world position of the pivot (interpolated)
    pub size: Vec2,
    pub pivot: Vec2,                      // normalized; top-down default (0.5, 1.0) = feet
    pub rotation: f32,
    pub color: Color,
    pub layer: u8,
    pub sort: SortMode,                   // YSort | Fixed(u32)
    pub flip: Flip,                       // mirrors about the pivot (ADR-0035)
    pub blend: SpriteBlend,               // Alpha | Additive | Multiply (M13.5, ADR-0118)
}
```

## Sort keys

Every world sprite gets a `u64` key, and the keys are sorted with
`sort_unstable_by_key`. Stability comes from the low bits.

```
 63        56 55                              24 23              8 7       0
┌───────────┬──────────────────────────────────┬─────────────────┬─────────┐
│ layer u8  │ depth u32                        │ texture id u16  │ seq u8* │
└───────────┴──────────────────────────────────┴─────────────────┴─────────┘
```

- **YSort:**
  - `depth = sortable_bits(position.y)`, where position is the pivot (feet).
  - `sortable_bits(f) = if f.to_bits() >> 31 == 1 { !f.to_bits() } else { f.to_bits() | 0x8000_0000 }`.
    This makes the unsigned key order match the float order, negatives
    included.
- **Fixed(n):** `depth = n`. Used for ground decals, UI-in-world and similar.
- **seq:** a submission counter modulo 256. It's a tiebreaker for sprites
  with equal depth, which avoids flicker between frames. Only the low 8 bits
  are used; that's acceptable because exact ties are rare and order within a
  tie is cosmetic.
  - As built, the renderer sorts by the layer and depth (`key >> 24`),
    then a group, 0 for a sprite and its text's place plus 1 for a glyph,
    then the texture bits, then the submission index, so the full index
    breaks ties instead of `seq` (M7.2, ADR-0054). At one layer and depth,
    every sprite then goes before every text's glyphs, whatever their
    textures, and the texts keep the order they were pushed in.
  - Ties then keep their submission order exactly, even when sprites are
    added before them: sprites submitted at 255 and 256 have `seq` 255 and
    0.
  - Exact ties are common, since every `Fixed(n)` sprite of a layer
    shares a depth.
- `Fixed(0)` is behind, and `Fixed(u32::MAX)` in front of, every y-sorted
  sprite of its layer. In-world UI goes in a higher layer.
- A tile layer goes before the sprites and glyphs of its layer and
  depth, and a run of particles after them (M14.3), its depth its
  `ParticleRun::y` when it is y-sorted: where its emitter was. A strip
  goes after the particles (M14.4), its depth the y of its first point
  when it is y-sorted.
- **Batching:**
  - Consecutive sprites with the same texture and pipeline go into one
    instanced draw. Since M13.5 the pipeline is the program and the
    sprite's blend mode, which the sort does not look at (ADR-0118).
  - Y-sorting interleaves textures, so **atlasing is what keeps draw
    counts low.** The cook tool packs each atlas group's sprites, a
    folder's by default, into as few atlas pages as possible.

## Instance data

`nadir-render` denies `unsafe`, so it cannot implement `Pod` for its own
structs. Instead, instances are packed into a reused `Vec<f32>`, which `gfx`
uploads (`f32: Pod` is implemented inside `gfx`). This is fully safe, and with
`extend_from_slice` it costs the same as a struct copy.

```rust
/// Logical layout of one sprite instance in the instance buffer (15 × f32 = 60 bytes).
pub const SPRITE_INSTANCE_FLOATS: usize = 15;

fn push_instance(out: &mut Vec<f32>, s: &SpriteDraw, placeholder: bool, snap_zoom: Option<f32>) {
    // From `s`: uv (0 to 1 for a placeholder), pivot and position (below), color.to_linear()
    out.extend_from_slice(&[
        position.x, position.y,          // location 0: pos (pivot, world)
        s.size.x, s.size.y,              // location 1: size
        pivot.x, pivot.y,                // location 2: pivot (normalized), 1 - x for flip.x, 1 - y for flip.y
        uv[0], uv[1], uv[2], uv[3],      // location 3: uv rect (flip applied by swapping)
        color[0], color[1], color[2], color[3], // location 4: linear color
        s.rotation,                      // location 5: rotation (radians, clockwise)
    ]);
}
```

- The vertex layout in the `sprite` pipeline and the shader interface
  constant must match this order. The parity test checks it.
- The unit quad's corner, 0 to 1 from the sprite's top left, is location 6,
  in a second vertex slot.
- The blit draws a quad whose clip-space corners and uv come from Rust
  (`BLIT_QUAD`), as the shaders rule asks: GL's bottom-up render targets
  are accounted for there.
- In pixel-perfect mode, an unrotated sprite's position is packed with its
  top-left corner moved to the nearest whole virtual pixel (ADR-0018). The
  corner's offset from the position, the pivot (mirrored by the flip)
  times the size, is first rounded to 1/256 of a world unit: a normalized
  pivot rounds in `f32` (7/13 × 13 is 7.0000005), which would move a
  corner on a half-pixel tie to the pixel below (ADR-0035).
- A flip mirrors the sprite about its pivot: the uv rect is swapped, and
  the packed pivot is `1 - x` for `flip.x` and `1 - y` for `flip.y`. A
  pivot in the middle of the width mirrors in place left to right; a
  sprite with its pivot at its feet hangs below them mirrored top to
  bottom, still sorted by its feet. Rotation turns the mirrored quad
  about the pivot.
- One dynamic instance buffer, sized to the frame's peak. It grows by
  doubling and never shrinks during a session.
- The unit quad is a static 4-vertex triangle strip.

## Tilemaps

- The layer data (tile indices per cell) is owned by the facade/scene. The
  renderer owns the chunks' GPU caches, keyed by the layer's handle.
- **Chunk:** 32×32 tiles, one instance buffer of tile instances (cell, atlas
  tile index, flags). Built on load; rebuilt only when a tile in the chunk
  changes (dirty flag).
- **Culling:** draw only the chunks that intersect the camera rect plus a
  one-tile margin.
- **Animated tiles:** each instance carries the tile's `frames` and
  `frame_ms`. The shader picks the frame from `RenderFrame.time`, so
  animation needs no CPU rebuild.
- **Tall tiles** (trees, wall tops): the level importer emits them as
  y-sorted sprites, not chunk tiles. Otherwise they can't interleave with
  characters.

As built (M4.5, ADR-0023):

```rust
pub struct TileSet { pub texture: Handle<Texture>, pub columns: u16, pub rows: u16 }
impl TileSet { pub fn block_uv(&self, index: u16, size: UVec2) -> Rect; }   // a tall tile's region
pub struct Tile { pub index: u16, pub frames: u16, pub frame_ms: u16, pub flip: Flip }
impl TileLayer {
    pub const CHUNK: u32 = 32;
    pub fn new(tileset: TileSet, size: UVec2, tile_size: f32, origin: Vec2) -> Self;
    pub fn get(&self, cell: IVec2) -> Option<Tile>;
    pub fn set(&mut self, cell: IVec2, tile: Option<Tile>);           // panics outside
    pub fn pack_chunk(&self, chunk: UVec2, out: &mut Vec<f32>) -> u32; // public for the bench
}
impl TileLayers { pub fn add(&mut self, layer: TileLayer) -> Handle<TileLayer>; get, get_mut, remove }
pub struct TileLayerDraw { pub tiles: Handle<TileLayer>, pub layer: u8, pub depth: u32 }
```

- **The data:** a `TileLayer` is a grid of square cells, each empty or a
  `Tile` of its `TileSet`, placed as a `TileGrid` is. The game keeps its
  layers in a `TileLayers` store; the facade's is a world resource. The
  renderer is given the store beside each frame, whose `TileLayerDraw`s
  name the layers to draw.
- **The tile set** is a whole texture cut into `columns` × `rows` equal
  tiles, numbered row by row. 0 counts as 1, and an index past the last
  tile wraps to the first. In pixel-perfect mode the layer's origin is
  moved to a whole virtual pixel, as sprite corners are. Its texels land
  on whole pixels when the tile size times the zoom is a whole multiple
  of a tile's texels.
- **Revisions, not dirty flags:**
  - Each chunk has a revision from one counter for the whole process. A
    new layer takes a fresh one, and each `set` that changes a cell gives
    its chunk a fresh one.
  - The renderer packs a chunk the first time the view shows it, and again
    only when its revision differs from the one it packed.
  - A layer replaced in place, or a store replaced whose handles come
    again, is never mistaken for one already packed. Frames that are not
    drawn need nothing.
- **The cache:** each chunk with tiles gets a `Static` buffer of 1,024
  instances the first time it has some. A layer's buffers are freed at the
  first frame after it leaves the store. A layer with no cells, or none in
  view, makes no buffer and no draw.
- **An instance** is `TILE_INSTANCE_FLOATS` = 6 `f32`s: the cell's column
  and row, then the tile's index, frames, frame length in ms, and flip
  bits (1: x, 2: y).
- **The `tile_chunk` program:**
  - Its `TileLayer` uniform block holds the snapped origin and the tile
    size, the tile set's columns and rows and a placeholder flag, and the
    time in whole milliseconds as a `uint`. Rust packs it as `u32`s, so
    the clock arrives bit-exact.
  - The vertex shader picks the frame, `(ms / frame_ms) % frames`, and the
    tile in `uint`, and flips the tile's corner.
  - The block is set once per layer, and each visible non-empty chunk is
    one instanced draw.
- **Culling:** the view's world rect (shake included), a tile wider all
  round, to the chunks whose cells overlap it. A cell that only touches
  its far edge does not count. A 480 × 270 view of 16-pixel tiles at zoom
  1 spans at most 2 × 2 chunks per layer.
- **Order:**
  - A tile layer sorts as a sprite at `SortMode::Fixed(depth)` in its
    layer, and before the sprites of the same layer and depth. So ground
    decals at `Fixed(0)` lie on ground tiles at depth 0, and tiles over
    every sprite of a layer go in a higher layer.
  - It goes into the sorted sprites at its place, splitting a batch it
    falls inside, and the sprite program, buffers and texture are bound
    again after it.
- **Textures:** a layer whose tile set's texture is loading is not drawn.
  A failed one shows all of its placeholder in every tile, when the server
  shows placeholders; otherwise nothing.
- **Time:** `RenderFrame.time` is a `Duration`, not the `f32` seconds
  first planned, which lose millisecond precision after about 4.6 hours.
  The facade sets it each frame from the simulation clock, ticks and
  `alpha`. The shader gets whole milliseconds, which wrap after 2^32,
  about 49.7 days.
- **Tall tiles:** a sprite whose `uv` is `TileSet::block_uv(index,
  size)`, y-sorted by its feet at the bottom of its cell. The facade's
  `load_level` spawns a level's tall tiles, the sandbox's tall walls
  among them, as entities with a `Sprite`.

## Camera and resolution

- `Camera2D { position, zoom: f32, shake: Vec2 }`. The `Camera` uniform
  (`View::uniform`), a scale and an offset, maps the world (+Y down) to
  clip space.
- **Pixel-perfect mode** (default when `virtual_resolution` is set):
  1. Render the world into an RT of exactly `virtual_resolution`.
  2. Upscale to the window by the largest integer factor that fits, with
     letterbox bars in the clear color.
  3. Snap the camera position to whole virtual pixels. As built
     (ADR-0018):
     - The view's top-left corner snaps, not its center, so that an odd
       virtual size stays on the pixel grid.
     - Halves round up, `floor(x + 0.5)`, so each pixel the camera moves
       moves the view by one.
     - Unrotated sprites snap their corners too.
     - The zoom is rounded to a whole number, at least 1.
     - The factor is the largest whole number that fits both sides, at
       least 1. The image is centered, with the odd pixel of a bar on the
       right or at the bottom, and cropped when the output is smaller than
       the virtual resolution.
  4. Optional smooth-camera mode: render with a one-pixel border and offset
     the upscale blit by the sub-pixel remainder, so slow pans don't stair-step.
- **Smooth mode:** render at native resolution, with zoom as a float.
  M18.6 will build it as the native-resolution mode (ADR-0104; G11 in
  `docs/space-fleet-games.md`): the world drawn at the window's size, at
  any positive zoom within limits the game sets, with unrotated sprites
  not snapped, so a battle or a campaign map can zoom out past the
  virtual resolution. It will add camera helpers: limits, smooth follow,
  and zoom to fit a rectangle. M18.7 will add a filter per atlas group,
  so painted art is filtered linearly beside sharp pixel art, and mipmaps
  (smaller copies of a page, for drawing it small) for groups drawn small;
  `assets-and-codecs.md`, "Atlas groups", says how the cook pads them.
- `screen_to_world` and `world_to_screen` account for the letterbox and
  scale, for mouse aiming.
- `WorldToScreen::new(camera, virtual_size, output_size)` maps world points
  onto an output as `world_to_screen` does, through the snapped view and
  the upscale, with no renderer: `point(world)`, and `scale()`, the output
  pixels a world unit spans (M14.5, ADR-0125). The facade's debug drawing
  uses it, in a frame system, where the renderer is out of reach.
- UI renders after the upscale, at native resolution. It has two choices:
  - a pixel-UI scale (an integer multiple of virtual pixels), or
  - a free scale from the settings UI-scale value (the facade's
    `UiSettings::scale`, which its settings file keeps: M9.3, ADR-0077).

  As built in M7.3 (ADR-0055), each `UiView` has one, `UiScale::Pixel(n)`
  or `UiScale::Free(s)`: see "The UI pass".

## Reloading

As built (M5.16, ADR-0042):

```rust
pub const SHADER_DIR: &str;                  // this crate's shaders/, where it was compiled
#[non_exhaustive]
pub enum Program { Sprite, TileChunk, Blit, Text, Strip }   // Text: M7.2, Strip: M14.4
impl Program {
    pub const ALL: &'static [Program];
    pub fn name(self) -> &'static str;           // its folder, and its pipeline's label
    pub fn vertex_file(self) -> &'static str;    // under SHADER_DIR: "sprite/sprite.vert.glsl"
    pub fn fragment_file(self) -> &'static str;
}
```

- **Who reads the files:** not the renderer, which has no feature and no
  file reading for it. The caller reads the sources and hands them to
  `Renderer::reload_program`; under `dev` the facade watches
  `SHADER_DIR`'s files and does so (M5.17). `SHADER_DIR` is the path on the
  machine that compiled the crate. For a crate taken from crates.io it is
  in cargo's registry, which the package's files reach but which cargo
  does not rebuild when its files change: edit the shaders of a path
  dependency or a `[patch]`, or the files and the sources compiled in
  drift apart.
- **The check:** before the device builds them, the sources are checked
  against the program's interface constant (`Interface::check`, in
  `shader.rs`), the parity check the tests ran before. Nothing they
  declare may differ from it:
  - each `in` variable of the vertex shader (`attribute` too) is one of
    its attributes, with its location and no other layout qualifier (a
    `component` binds it elsewhere), its GLSL type and its name;
  - each uniform block of either shader is one of its blocks;
  - each other uniform of either shader is one of its samplers, a
    `sampler2D`, unless it has a value of its own (`= …`): the renderer
    sets no plain uniform, and a uniform struct is refused;
  - the fragment shader has one output, an `out vec4`, not an array, at
    location 0 and index 0, and writes no `gl_FragColor` or
    `gl_FragData`: the renderer draws into one color.
  - An attribute, block or sampler the sources leave out is taken, as the
    device takes one the program does not use: it enables the attribute,
    and warns of the block or the sampler. The parity test runs the check
    on the included sources, and checks that they declare all of it.
  - It reads the declarations at the top level as the preprocessor reads
    the text before its directives, in one pass: a `\` before a newline
    joins the lines, `\r\n`, `\n\r` and a `\r` alone are each one
    newline, each comment is a space, and a `"` starts a string, to the
    next `"` or the end of its line, in which no comment starts. As Mesa's
    preprocessor does, the line of a directive it does not take apart
    (`#pragma`, `#error`, `#extension`, or one it does not know; its name
    found after spaces and comments) keeps its text. Each line that
    starts with `#` is then left out.
    It neither expands macros nor chooses a branch of an `#if`: a
    declaration a macro makes is not seen, and every branch is read (the
    same declaration in each is one). Sources whose braces do not pair
    up, or whose branches do not each hold whole statements at the top
    level and end with the braces as deep as the others, are refused.
    Locations are GLSL integers: `010` is 8, and `0x6` is 6. An
    initializer's commas, inside its parentheses, part no declarations.
  - The device then compiles and links the sources, checks the blocks'
    sizes, and refuses an active block the description leaves out. A
    block's members are checked by its size alone: they must keep their
    types and order, which Rust packs.
- **A refusal** keeps the program it had, and the next frame draws as the
  last did. It is `RenderError::Gfx`, with `GfxError::Interface` saying
  what differs, with the attribute or the blocks the program has (the
  check's, or the device's for a block's size), or `GfxError::Shader`
  with the stage and the driver's log. `RenderError` is exhaustive (as
  of 0.4), so a refusal has no variant of its own; its message reads "the
  shaders do not fit their pipeline" for an `Interface` one.
- **The sprite, text and strip programs** have a pipeline in each blend
  mode (M13.5, ADR-0118; the strip's since M14.4), which a reload rebuilds
  together: the multiply one
  from the sources with `#define NADIR_MULTIPLY` after their first line,
  so a driver's log of that pipeline numbers the lines after the first
  one more than the file does. If any of the three fails, the reload
  destroys those it made and keeps the three it had, which its tests
  check with nadir-gfx's `Device::live_pipelines`.
- **A success:** the next `render` draws with the new program, and the
  old one is destroyed at once; OpenGL deletes a program in use once it is
  no longer current. Metal (M10) may need to keep it until the GPU is done
  with it, as ADR-0042's "Revisit when" says of a replaced texture.
- **What the check does not see:** an edit that keeps the interface and
  draws something wrong, such as a fragment shader reading an input the
  vertex shader does not write, which GLSL 330 leaves undefined and Mesa
  links.
- **Textures:** each frame looks each texture handle's `TextureId` up in
  the asset server, so a texture reloaded behind its handle
  (`AssetServer::reload`, M5.15) is drawn with its new texels from the
  first frame after the finish that swaps it in, and with the old ones
  until then, with no renderer change. Its size may change: a sprite's uv
  is a fraction of the texture. A reload that fails keeps the texels it
  had.

## Text

As built in M7.2 (ADR-0054), in the world pass. Screen-space text, at the
window's resolution after the upscale, is the UI pass's (M7.3, ADR-0055):
`UiList::text` takes the same `TextDraw`, laid out alike.

```rust
impl Font {                                  // the asset of atlas/<font>.font.kbj
    pub fn load_now_in(server: &mut AssetServer, path: &str, scope: Scope,
                       ctx: &mut FinalizeCtx<'_>) -> Result<Handle<Font>, AssetError>;  // font, atlas, pages
    pub fn face(&self) -> &str; size() -> i32; line_height() -> u32; base() -> u32;
    pub fn atlas(&self) -> &str; sprite() -> &str;          // where its glyphs' frames are
    pub fn glyph(&self, c: char) -> Option<Glyph>; fallback() -> Glyph; kerning(a, b) -> i32;
    pub fn measure(&self, text: &str, layout: &TextLayout) -> UVec2;
    pub fn layout(&self, text: &str, layout: &TextLayout, out: &mut Vec<PlacedGlyph>) -> UVec2;
}
impl Glyph { frame() -> Option<usize>, offset() -> IVec2, advance() -> i32 }
#[non_exhaustive] pub struct TextLayout { pub max_width: Option<u32>, pub align: Align, pub markup: bool }
pub enum Align { Left, Center, Right }
#[non_exhaustive] pub struct PlacedGlyph { pub character: char, pub byte: usize, pub glyph: Glyph,
                                           pub position: IVec2, pub run: Option<Color>,
                                           pub missing: bool, pub line: u32 }
pub struct Escaped<'a>(pub &'a str);         // Display doubles each `{`

#[non_exhaustive] #[derive(Clone, Copy)]
pub struct TextDraw { pub font: Handle<Font>, pub position: Vec2, pub pivot: Vec2 /* (0, 0) */,
                      pub layout: TextLayout, pub color: Color, pub glyphs: GlyphMode /* Mask */,
                      pub layer: u8, pub sort: SortMode,
                      pub blend: SpriteBlend /* Alpha; M13.5 */ }
pub enum GlyphMode { Mask, Rgba }
impl TextList { push(draw, &str), write(draw, fmt::Arguments), iter() -> (&TextDraw, &str),
                len(), is_empty(), clear() }
```

- **The font asset:** `Font` is the cook's font file, read with
  `nadir_codec::font::parse` (`assets-and-codecs.md`, "Font file"): data
  only, no placeholder, made before a window opens if need be. It refuses
  an atlas path that is not an atlas file's, and offsets, advances,
  kerning or a line height past ±32767.
- **Its atlas, by path:** an asset cannot see another, so each frame the
  renderer finds a text's atlas file, the font's sprite in it, and the
  pages' textures by their paths in the asset server. A reload of the
  font, the atlas or a page is drawn from the next frame. A game loads all
  three with `Font::load_now_in`, which also checks that the atlas has the
  sprite with every frame the glyphs name; `server.load::<Font>` loads the
  font file alone, whose texts are then not drawn.
- **Not ready:** a text whose font, atlas or sprite is not ready, not
  loaded or does not fit is not drawn (`skipped_texts`); a glyph whose page
  is still loading, not loaded, or failed with no placeholder, is not
  drawn (`skipped`); a page that failed shows the placeholder, through the
  sprite program. An atlas or a page not loaded at all, and an atlas that
  does not fit, are logged once a font.
- **Layout** (`Font::layout` and `Font::measure`, which agree):
  - whole pixels of the font from the block's top-left corner;
  - `\n` breaks a line, a `\r` takes no room; lines are `line_height`
    apart, and `""` is one line;
  - each glyph's rectangle at the pen plus its offset; the pen moves by its
    advance, and before it by the kerning of the glyph before it on the
    line;
  - wrap at a max width: at the last run of spaces before a character that
    would pass it, the run dropped; a word wider than the width alone
    breaks between its characters, one at least a line; spaces at a line's
    end take no room, and spaces that start a paragraph are kept;
  - left, center and right alignment within the widest line, or the max
    width if that is wider; the odd pixel of the middle to the right;
  - a missing character draws the font's `fallback` (BMFont's fallback
    glyph, else its `?`), with no kerning either side, and is logged once
    a font and character; a control character the font lacks takes no
    room; a no-break space the font lacks is its space, never a break;
  - per-run color via a tiny markup: `{c:#ff0}text{/c}`, with 3, 4, 6 or 8
    hex digits; `{{` is a `{`; a run lasts across lines; anything else is
    drawn as written; a run's alpha is multiplied by the text's.
    `Escaped` doubles the `{` of a player's text written into markup, and
    `TextLayout::markup` false draws every character.
- **Drawing:** each glyph is a sprite instance of its trimmed frame, at its
  rectangle plus the frame's offset, its pivot (0, 0), unrotated, with its
  corner snapped as a sprite's. The block's corner is moved from
  `position` by the pivot times the block's size rounded to whole pixels,
  so that every glyph snaps alike. Glyphs are planned with the sprites at
  their text's layer and depth (`YSort` by `position.y`): at one depth,
  every sprite, then each text in the order it was pushed, its glyphs by
  page; a tile layer goes before them all.
- **The `text` program** (alpha mask × tint): the sprite's instances and
  vertex shader, `vec4(tint.rgb, tint.a × texel.a)`. `GlyphMode::Rgba`
  draws a text with the sprite program, for pages whose colors matter,
  such as BMFont's `alphaChnl=2` outlines.
- **No allocation once warm:** `TextList` keeps one buffer of characters
  (`write` formats into it), and the renderer's lists of laid-out glyphs,
  pages and quads are reused.

## The UI pass

As built in M7.3 (ADR-0055): sprites and texts drawn on the output after
the blit, at the output's resolution, in `RenderFrame::ui`; and strips,
since M14.4 ("Strips and vector shapes").

```rust
pub struct UiList { /* private */ }          // RenderFrame::ui; cleared with the frame
impl UiList {
    pub fn set_view(&mut self, view: UiView);  // the view of what is pushed from now on
    pub fn view(&self) -> UiView;              // the default before any: pixel UI, unclipped
    pub fn sprite(&mut self, sprite: SpriteDraw);
    pub fn text(&mut self, draw: TextDraw, text: &str);
    pub fn write(&mut self, draw: TextDraw, args: fmt::Arguments<'_>);
    pub fn strip(&mut self, draw: StripDraw, points: &[StripPoint]);   // M14.4
    pub fn shape(&mut self, draw: StripDraw, shape: StripShape<'_>);   // M14.4
    pub fn view_image(&mut self, image: ViewImage);                    // M15.5, "Views inside the UI"
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (UiDraw<'_>, UiView)>;
    pub fn len(&self) -> usize; is_empty(); clear();
}
#[non_exhaustive] pub enum UiDraw<'a> { Sprite(&'a SpriteDraw), Text(&'a TextDraw, &'a str),
                                        Strip(&'a StripDraw, &'a [StripVertex]),
                                        ViewImage(&'a ViewImage) }
pub struct UiView { /* private */ }          // Default: UiScale::Pixel(1), unclipped
impl UiView { new(scale) -> Self, clipped(self, rect: Rect) -> Self, scale(), clip() -> Option<Rect> }
#[non_exhaustive] pub enum UiScale { Pixel(u32) /* default 1 */, Free(f32) }
pub struct UiSpace { pub scale: f32, pub origin: IVec2, pub size: Vec2, pub rect: IRect, /* private */ }
impl UiSpace { new(scale, virtual_resolution, output_size), to_ui(screen), to_screen(ui) }
```

- **Units:** a sprite's position and size, and a text's position, are in
  UI units; a UI unit is a pixel of a text's font.
- **Order:** by layer, then by a `Fixed` depth (`YSort` is 0: nothing on
  screen is sorted by its y), then in the order pushed, sprites and texts
  alike: a window's panel, its labels, then a later window over both. A
  text's glyphs keep its place, grouped by page. Runs of one texture, one
  program and one view are one draw. The camera plays no part.
- **Views:** `set_view` holds across the systems that push until the next
  call, so each sets its own; a view nothing was pushed in is dropped. A
  view changes no order. `UiView::clipped` intersects the clip it had,
  for a list inside a window; a rect outside it, with no area, or with a
  NaN edge cuts everything, never "no clip". Edges may be infinite.
  `UiView::new` holds the scale it is given (`Pixel(0)` is `Pixel(1)`, a
  free scale held as below), so views of one scale are equal.
- **Scales** (`UiSpace::new`):
  - `Pixel(n)`: a UI unit is `n` virtual pixels (0 is 1): `n` × the
    upscale factor output pixels from the image's corner, the size the
    virtual resolution over `n`, cut to the image (not the bars). Corners
    snap to whole UI units, halves up.
  - `Free(s)`: `s` physical output pixels a unit, from the output's
    corner, over all of it. Below 1/8 is 1/8, above 64 is 64, NaN is 1.
    Corners snap to whole output pixels. Only a whole `s` puts every texel
    on whole pixels.
- **Packing:** the UI's instances are in output pixels, after the
  world's in the one instance buffer; its camera uniform maps pixels to
  clip space, once a frame. An unrotated sprite's two corners snap (its
  pivot's offset rounded to 1/256 first, the flip mirrored about it), so
  sprites that share an edge share it at any scale; it is packed by its
  corner. A rotated one is scaled, not snapped. A glyph's corner snaps,
  and its size is its own scaled (rounded to whole pixels at a free
  scale), so a character is one width wherever it lands.
- **Clips:** a view's clip in output pixels, its edges snapped as corners
  are, inside the space's `rect`, is the scissor of its draws. A quad
  with no pixels, or wholly outside it (a rotated one by the box around
  its corners), is not drawn nor counted; a text is still laid out whole.
- **Mapping:** `UiSpace::to_ui` maps the pointer (`Input::pointer`, the
  output's pixels) to UI units; `Renderer::ui_space` is `UiSpace::new`
  with the renderer's virtual resolution, and needs no GPU.
- **Not ready:** as the world's: a sprite whose texture is loading is not
  drawn, a failed one shows its placeholder; a text's font, atlas and
  pages are found by path (see "Text"). What is not ready counts in
  `skipped` whether a clip would cut it or not.
- **No allocation once warm:** the list's buffers, and the renderer's
  plan, quads and packed instances for the UI, are reused.

## Debug draw

- `DebugDrawList`: `line(a, b, color)`, `rect(r, color)`, `circle(c, r, color, segments)`,
  `text(pos, str)`.
- Compiled in every build, but only the facade's `dev` systems fill it. In
  release it stays empty and costs one branch.
- Not built: M7.12's overlays are the facade's (ADR-0064). Since M14.5
  (ADR-0125) they draw their lines as strips of the debug UI's white
  texel in the frame's UI, a pixel of the output wide at any zoom, in a
  view at a free scale of 1 cut to the virtual image, mapped there by
  `WorldToScreen`; and their texts as texts. A list of render's own would
  draw outside `dev` too.
- Games draw debug marks of their own through the facade's `DebugDraw`
  (M13.7; `debug-tools.md`, "Debug drawing for games"), drawn as M7.12's
  overlays are.

## Blend modes

Built in M13.5 (ADR-0118: a multiply texel mixes toward white by its
alpha), from `docs/space-fleet-games.md`, G8 (ADR-0104). Before it, every
sprite, glyph and UI quad was drawn with nadir-gfx's `Alpha`.

```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SpriteBlend { #[default] Alpha, Additive, Multiply }
// SpriteDraw::blend and TextDraw::blend; the facade's Sprite::blend,
// which prefabs hold as "Alpha", "Additive" or "Multiply".
```

- **What each mode does,** in linear light (`gfx.md`), with `src` the
  sprite's color (its texel times its tint), `a` its alpha and `dst` what
  is under it:
  - `Alpha` paints over: `src × a + dst × (1 − a)`.
  - `Additive` adds light, for lasers, glows and explosions:
    `src × a + dst`.
  - `Multiply` darkens, for shadows: `dst × (1 − a + src × a)`. nadir-gfx's
    `Multiply` is `src × dst`, so the multiply pipelines' fragment shader
    first mixes its color toward white by its alpha. A clear texel then
    leaves what is under it, and an opaque one multiplies it.
  - `Additive` and `Multiply` keep the target's alpha.
- **Where it applies:** world sprites, texts and strips, and the UI's
  sprites, texts and strips, each carry their own mode. A text's glyphs take its mode, in the
  sprite program (RGBA glyphs, and a failed page's placeholder) or the
  text program (masks). Tile layers are drawn with `Alpha`.
- **The pipelines:** the sprite and text programs, and since M14.4 the
  strip program, have three pipelines each, one per mode, from one pair
  of files. The multiply ones are made from the files with
  `#define NADIR_MULTIPLY` added after the first line, the `#version`
  line, which turns on the fragment shaders' `#ifdef NADIR_MULTIPLY`
  branch, the mix toward white. That makes 12 pipelines in all, with
  `tile_chunk`, `blit`, and since M15.5 the sprite program once more, for
  the world views' images, whose colors are already times their alpha
  (premultiplied).
- **Batches:** a batch is one texture, program and mode. The sort order
  stays layer, then depth; the mode is not in it, so a batch breaks where
  the mode changes, as it does where the texture does. Effects belong in a
  layer of their own.

## Culling

Built in M13.6 (ADR-0119: extraction culls sprites, and the renderer the
world's glyphs, by the view grown by half a pixel), from
`docs/space-fleet-games.md`, G12. Culling skips what the camera's view
misses before it is sorted, packed and drawn, so a scene of thousands of
sprites, most of them out of view, pays for the few it shows. Tile chunks
were culled to the view before (M4.5, "Tilemaps" above).

```rust
impl Camera2D  { pub fn cull_rect(&self, virtual_size: UVec2) -> Rect; }
impl SpriteDraw { pub fn bounds(&self) -> Rect; }
pub struct FrameStats { /* … */ pub culled_glyphs: u32, /* … */ }
```

- **The test:** a sprite or a glyph is culled when its box does not
  overlap the cull rect with a nonzero area (`Rect::intersects`): a box
  that only touches it is culled.
- **The cull rect:** the view the renderer draws, the camera's position
  moved by its shake, at the zoom rounded to a whole number, with its
  top-left corner on a whole virtual pixel; grown by half a virtual pixel
  on every side. An unturned quad whose box misses the view draws no
  pixel even after the renderer moves its corner to a whole pixel: the
  move takes it at most half a pixel in, short of the centers of the
  pixels at the edge. The half pixel is room for rounding, chiefly the
  GPU's sine and cosine on a turned quad's corners, which differ a little
  from the processor's. A sprite one virtual pixel or more out of view is
  culled.
- **The box:** `SpriteDraw::bounds`, the sprite's size placed by its
  pivot, mirrored by its flip, and turned by its rotation about the
  pivot, as `sprite.vert.glsl` turns it; for a turned sprite, the
  smallest box aligned with the axes that holds its four corners.
- **Sprites:** the facade's `nadir::extract_sprites` skips each entity's
  sprite whose box, where the frame draws it, misses the cull rect of
  the frame's camera, which the game's `Camera` stage has set, for
  `Config::virtual_resolution`. It counts them for the stats overlay
  (F1). The renderer draws every sprite it is given: a game that pushes
  its own can skip them with the same two functions.
- **Texts:** the renderer leaves out each glyph of the world's texts
  whose quad misses the cull rect, before it looks up the glyph's page,
  and counts them in `FrameStats::culled_glyphs`. A text wholly out of
  view is still laid out, and counted in `texts`. The UI's texts are cut
  by their views' clips, not by the world's view.
- **Particles:** the facade's `nadir::extract_particles` packs a pool
  only when its box, `ParticlePool::bounds`, overlaps the cull rect, and
  counts the particles of the rest for F1 (M14.3, below). The box holds
  each particle's quad however it is turned: its position, grown on every
  side by the farthest a corner of the clip's frames is from its pivot,
  times its scale.
- **Strips:** the renderer draws every strip of `RenderFrame::strips`,
  and the GPU cuts what falls outside the view; the UI's are left out
  when wholly outside their view's clip (M14.4). The facade leaves out a
  trail whose points' box, grown by half its width, misses the camera's
  cull rect (M14.5). What is in a hidden group of entities is left out before
  any of this, and is not counted as culled (M18.4; `ecs.md`, "Groups"). A
  spatial index for sprites that
  never move waits for the backlog's ECS change detection.
- **World views (M15.5):** a frame with views shows more of the world than
  its camera does. `RenderFrame::culling(virtual_size)` gives a
  `WorldCulling`, whose `shows(layer, bounds)` is true when the box
  overlaps the camera's cull rect, or that of a view that draws the layer.
  The facade's three extraction systems ask it, so the game must set its
  views in the `Camera` stage, as it does its camera. The renderer then
  leaves out of each pass the sprites and strips that pass does not show;
  without views, it draws every one it is given, as before.

## Particles

Built in M14.2 and M14.3 as described here, from
`docs/space-fleet-games.md`, G9 (ADR-0104, the space fleet milestones).
ADR-0122 set the cap, at most 20,000 particles alive at once, with a
budget of their own; ADR-0123 how the facade shares the cap among its
pools, and the clip of a sprite with no tags.

- Particles are cosmetic: no entity each, never saved, not in the world
  hash, and never read by gameplay. They run in the facade's `Animate`
  frame stage with the frame's time step, on random numbers of their own,
  so gameplay's random numbers don't change with the frame rate.
- A `particles` module that knows nothing of entities: a pool per emitter
  with a fixed capacity, kept as arrays of positions, velocities, ages,
  lifetimes, rotations, scales and colors (one array per field, so that a
  pass over one field reads memory in order). Packing writes them as
  sprite instances; a whole emitter sorts as one, by its layer and depth,
  so an emitter on one atlas page is one draw.
- Its emitter is an `EmitterDef`, read by `nadir-codec` from a file the
  cook checks, `data/particles/<name>.jsonc` cooked to `.kbj`
  (`assets-and-codecs.md`, "Emitter file reader" and "Particle
  emitters").

```rust
pub const MAX_PARTICLES: u32 = 20_000;  // nadir_codec::emitter::MAX_PARTICLES

pub struct EmitterPlace { pub position: Vec2, pub direction: f32 }  // radians, clockwise from +x

pub struct ParticleFrame {
    pub texture: Handle<Texture>, pub uv: Rect, pub size: Vec2, pub pivot: Vec2,
    pub duration: Duration,
}
pub struct ParticleClip { /* frames, looping, and the textures they use */ }
impl ParticleClip {
    pub fn new(frames: Vec<ParticleFrame>, looping: bool) -> Option<Self>; // None with no frames
    pub fn still(texture: Handle<Texture>, uv: Rect, size: Vec2, pivot: Vec2) -> Self;
}

pub struct ParticleRun {
    pub texture: Handle<Texture>, pub layer: u8, pub sort: SortMode, pub blend: SpriteBlend,
    pub y: f32,                      // its depth when y-sorted: where its emitter last was
    pub start: u32, pub count: u32,  // instances, in the caller's buffer
}

impl ParticlePool {
    pub fn new(def: &EmitterDef, rng: Pcg32) -> Self;            // allocates its arrays once
    pub fn update(&mut self, dt: Duration, place: Option<EmitterPlace>);
    pub fn restart(&mut self);                                   // emitting time back to 0
    pub fn bounds(&self, clip: &ParticleClip) -> Option<Rect>;   // None with no particle
    pub fn pack(&self, clip: &ParticleClip, sort: SortMode,
                instances: &mut Vec<f32>, runs: &mut Vec<ParticleRun>);
    pub fn len(&self) -> usize;  pub fn capacity(&self) -> usize;  pub fn refused(&self) -> u64;
    pub fn layer(&self) -> u8;   pub fn blend(&self) -> SpriteBlend;
}

pub struct ParticleList { /* instances and runs, kept from frame to frame */ }
impl ParticleList {
    pub fn push(&mut self, pool: &ParticlePool, clip: &ParticleClip, sort: SortMode);  // pack
    pub fn instances(&self) -> &[f32];  pub fn runs(&self) -> &[ParticleRun];
    pub fn clear(&mut self);
}
```

- **Capacity.** A pool's capacity is its emitter's, at most
  `MAX_PARTICLES`. It allocates its arrays when it is made and never
  again. A full pool refuses new particles and counts them in
  `refused`; the facade keeps the total over every pool to the cap
  (M14.3).
- **Updating.** `update` first ages every particle by `dt`, drops those
  whose life is over, and moves the rest, keeping their order, oldest
  first. With a place, it then emits for `dt`; with `None`, its emitting
  time stands still, so a stopped emitter takes up where it stopped.
  - Motion: each step adds the acceleration times the step to the
    velocity, multiplies it by `e^(−drag × step)`, and moves the particle
    by the velocity times the step.
  - A particle's scale and color are its emitter's curves at its time of
    life, `age / lifetime`: linear between the keys, and exactly a key's
    value at its time. Colors mix in linear light.
- **Emitting at a rate.** An emitter makes exactly `floor(rate × t)`
  particles in `t` seconds of emitting, however its updates divide the
  time; the `k`th is born at `k / rate`.
  - The emitting clock counts whole nanoseconds, and the rate is an
    `f64`, so that 144 a second at steps of 6,944,444 ns, or 0.7 a
    second, never makes a particle a step early or late.
  - A new particle starts on the line between where the emitter was at
    its last update and where it is now, at its time of birth, and has
    already moved for its age. A moving emitter leaves an even trail,
    not clumps, at any frame rate.
  - Particles of the rate born the longest lifetime or more before the
    update ends are skipped, not refused, since they would be gone unseen. When the pool
    has too little room, it keeps the newest, which would outlive the
    others, and counts the rest as refused; so one long update, such as
    after a pause, makes at most a pool's worth.
- **Bursts.** Each burst fires once, when the emitting clock reaches its
  time in milliseconds, before the rate's particles of that update.
- **Packing.** `pack` appends one instance a particle, in the sprites'
  layout ("Instance data"): its position, its frame's size times its
  scale, its frame's pivot and uv, its linear color, and the angle it
  flew off at as its rotation, so a frame drawn pointing right points
  the way it first flew. It adds a `ParticleRun` for each texture of the
  clip that a particle shows, with the pool's layer and blend mode and
  the caller's `sort`: one run, for a clip on one atlas page.
  - A clip's frames show for their durations, from the particle's birth;
    a looping clip starts again, and one that doesn't keeps its last
    frame.
  - `pack` reads the pool and writes only to the caller's buffers, so
    `nadir-bench` times it without a GPU (`particles_20k`).
- **Restarting.** `restart` sets a pool's emitting time back to 0, so its
  bursts fire again, and its next update that emits starts where it is
  given, with no trail. Its particles stay. It allocates nothing, so the
  facade plays a burst again in an empty pool.
- **Drawing (M14.3).** `RenderFrame::particles`, a `ParticleList`, holds
  the frame's packed particles and their runs; the frame clears it, and
  its buffers are kept.
  - Each run is drawn at its sort key ("Sort keys" above): after the
    sprites and glyphs of its layer and depth. Its instances go in the
    instance buffer after the world's sprites and glyphs, and before the
    UI's.
  - Its particles are drawn as they were packed, none moved to a whole
    pixel, and counted in `FrameStats::particles`.
  - A run whose texture is still loading is not drawn, and its particles
    are counted in `skipped`. One whose texture failed shows all of its
    placeholder on each particle, as a sprite does.
- **In the facade (M14.3).** As built in `crates/engine/src/particles.rs`
  (ADR-0123):
  - An `Emitter` is the asset of an emitter file, `data/particles/*.kbj`.
  - A `ParticleEmitter` component emits on its entity, from an offset
    turned with it, toward its rotation plus an angle, while `emitting`.
    It sorts by `SortMode`, y-sorted by default. It is added in code
    only, not reflected (the user's choice; a backlog row waits on
    M14.7).
  - `Particles::burst(emitter, position, direction)` queues one play of
    an emitter's bursts at a place: from a tick, it shows in that frame.
  - The resource `Particles` keeps a pool for each emitter on an entity
    and for each burst playing. Each pool reserves its emitter's
    capacity under `MAX_PARTICLES`. An empty pool waits to be played
    again, by a burst of its emitter or another entity; when there is no
    room, the pools that waited longest are dropped first.
  - **Groups** (M18.4, ADR-0144; `ecs.md`, "Groups"): a pool is of its entity's
    group, and stays so once the entity is gone. It stands still while the group
    is stopped, keeping its place under the cap, isn't drawn while the group is
    hidden, and goes as the group is unloaded. A burst is of no group, unless
    `Particles::burst_in(group, emitter, position, direction)` gives it one.
  - A burst that does not fit is dropped, and its particles are counted
    as refused, with those the pools refuse. An emitter on an entity that
    does not fit waits, emitting nothing, and is counted. F1 shows both,
    in amber once either is above 0, and the particles drawn and culled.
  - A pool's clip is the one its emitter names in `Clips`. A sprite of
    an atlas with no tags gets a clip of its first frame, so an emitter
    can name a still sprite. An emitter whose clip is not in `Clips`, or
    has a frame with no placement, draws nothing, and is logged once.
  - While `cargo dev` runs, an emitter file that changes starts its
    pools anew from it, and an atlas that changes changes the clips its
    particles show.

## Strips and vector shapes

Built in M14.4 as described here (ADR-0124: a strip snaps as a whole by
its first point), from `docs/space-fleet-games.md`, G10 (ADR-0104). The
facade's trails and debug drawing use them since M14.5 (ADR-0125).

A strip is a run of points, each with a width, a color and a `u`
coordinate along a texture, drawn as a band of triangles, two vertices a
point. Beams, trails, outlines, range rings and shield bubbles are strips:
shapes that a sprite, a fixed quad, cannot bend into.

```rust
pub struct StripList { /* private */ }        // RenderFrame::strips; a UiList holds one too
impl StripList {
    pub fn push(&mut self, draw: StripDraw, points: &[StripPoint]);
    pub fn shape(&mut self, draw: StripDraw, shape: StripShape<'_>);
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&StripDraw, &[StripVertex])>;
    pub fn len(&self) -> usize; is_empty(); clear();
}
pub struct StripPoint { pub position: Vec2, pub width: f32, pub color: Color, pub u: f32 }  // new(..)
#[non_exhaustive]
pub struct StripDraw { pub texture: Handle<Texture>, pub uv: Rect, pub fill: StripFill,
                       pub layer: u8, pub sort: SortMode, pub blend: SpriteBlend }
                       // new(texture): all of it, stretched, y-sorted in layer 0, Alpha
pub enum StripFill { #[default] Stretch, Repeat }
pub struct StripVertex { pub position: Vec2, pub u: f32, pub v: f32, pub color: Color }
#[non_exhaustive]
pub enum StripShape<'a> {
    Line { from: Vec2, to: Vec2, width: f32, color: Color },
    Polyline { points: &'a [Vec2], width: f32, color: Color },
    Circle { center: Vec2, radius: f32, width: f32, color: Color },
    Arc { center: Vec2, radius: f32, start: f32, end: f32, width: f32, color: Color },
    Rect { rect: Rect, width: f32, color: Color },
    Convex { points: &'a [Vec2], color: Color },
    Ring { center: Vec2, inner: f32, outer: f32, color: Color },
    Sector { center: Vec2, radius: f32, start: f32, end: f32, color: Color },
}
pub const STRIP_MITER_LIMIT: f32 = 4.0;
```

- **Vertices:** each point makes two, half its width to either side of
  the path: `v` 0 on the strip's left on screen as it goes from its first
  point to its last, and 1 on its right, both at the point's `u` and color. Where
  the path turns, the sides meet in a miter, on the line that halves the
  turn. A turn whose miter would be longer than `STRIP_MITER_LIMIT` (4,
  SVG's default) times the width, where the segments meet at less than
  about 29°, is beveled instead, with two pairs of vertices at its point. The ends are cut
  square across their points. Widths, colors and `u` are mixed between the
  points, so a strip can narrow to nothing and fade. Since `u` belongs to
  a point, a texture stretches a little along the outer side of a
  mitered turn, which is longer than the inner one, over the segments on
  either side of it.
- **What draws nothing:** a point in the place of the one before it is
  left out. A strip whose positions, widths or `u`s are not all finite,
  whose widths are all 0 or less, with fewer than two points in different
  places, or whose vertices pass `f32`'s range, is not added; nor is a
  shape with no area or with a number that is not finite. None of them
  panics.
- **The texture:** its region, `uv`, is stretched along `u` once, from 0
  to 1 (a `u` outside them shows the region's edge), or repeated each 1
  of `u`; across the strip, it goes from `v` 0 to 1. It is sampled no
  nearer the region's edges than the middle of their texels, so that an
  atlas's neighboring regions never show. A strip whose texture failed
  shows all of its placeholder; one whose texture is loading is not
  drawn, and counts in `skipped`. It may use any blend mode, as a sprite
  does.
- **Shapes** (`StripShape`): angles are radians, clockwise on screen from
  +x. Curves are cut into straight segments that stray at most a quarter
  of a unit (a world unit, or a UI unit) from the outer edge, 8 to 256 a
  whole turn, counted by the sagitta's approximation so that every system
  cuts them alike; a whole turn closes exactly.
  - Lines: `Line` (`u` 0 to 1), `Polyline` (`u` by the distance along
    it), `Circle` (its outline, `v` 0 outside, `u` once round from angle
    0) and `Arc` (clockwise when `end` is greater, at most a whole turn).
  - Fills: `Rect` (an outline inside its edges, its corners mitered, which
    fills the rectangle past half its size), `Convex` (a convex polygon
    filled, its corners taken alternately from either end, so that each
    three in a row are a triangle of it, the region spread over its
    bounding box), `Ring` (from `inner` to `outer`, an `inner` below 0
    being 0: a disc) and `Sector` (from the center to the edge between two
    angles, as a shield's bubble).
- **On the pixel grid** (ADR-0124, the user's choice): each strip moves
  as a whole, by the one offset that puts its first point on the center
  of a virtual pixel, for a line, or on a whole pixel, halves up, for a
  fill, so that it keeps its shape as it moves. A line of an odd whole
  width through whole coordinates, such as a line 1 pixel wide, then
  covers whole pixels; the edges of an even width cross pixel centers.
  The first point is a line's `from`, a polyline's first, a circle's at
  angle 0, an arc's at `start`, a rectangle's top-left corner, a
  polygon's first, and a ring's or a sector's center. In the UI, the grid
  is the UI unit's at a pixel scale, and the output pixel's at a free one.
- **Order:** a world strip is drawn by its layer and depth, the y of its
  first point when it is y-sorted, after the tile layers, sprites, glyphs
  and particles of its layer and depth; strips at one layer and depth go
  in the order pushed. A UI strip keeps its place among the UI's sprites
  and texts ("The UI pass").
- **Draws:** the `strip` program, with a pipeline for each blend mode,
  draws vertices with no instances: 13 floats each (its position, `u` and
  `v`, the region, the color in linear light, and the fill), the world's
  and then the UI's in one vertex buffer that grows by doubling and never
  shrinks. Each strip's first and last vertices are packed twice, so that
  strips packed one after another draw as one triangle strip, the
  triangles between them having no area. A run of strips of one texture
  and blend mode with nothing drawn between them (and in the UI, one view)
  is one draw. `FrameStats::strips` and `ui_strips` count the strips drawn,
  and `batches` and `ui_batches` their draws.
- **No allocation once warm:** a list makes each strip's vertices as it
  is pushed, into one buffer that it keeps when cleared, and the
  renderer's plan, runs and packed vertices are reused. The facade's
  steady-frame test draws strips in the world and the UI, and counts no
  allocation.
- In the facade, built in M14.5 (ADR-0125): a `Trail` component keeps its
  entity's last places, one a tick, in a ring of its length in ticks and
  one more, and draws them each frame as one strip of its `StripDraw`:
  from where the entity is drawn, between its last two ticks, back to the
  oldest, its width and its color's alpha falling to nothing with each
  point's age, which is also its `u`. Its end lies between its two oldest
  places, so it moves smoothly as each place is kept. While the entity's group
  is stopped, its trail keeps no place and stands still, as in a pause, and
  while the group is hidden it is not drawn (M18.4, ADR-0144). The facade's
  golden scene `trail` draws one.

## Views inside the UI

Built in M15.5 (ADR-0132: views in four named slots, each with a mask of
layers, drawn only while the UI shows them), from
`docs/space-fleet-games.md`, G15. A world view is a second look at the
frame's world, by a camera of its own, drawn into an image that the UI
shows: a minimap, a radar, or a ship turning on a pedestal in a screen.

```rust
pub const MAX_WORLD_VIEWS: usize = 4;
pub enum ViewSlot { A, B, C, D }             // ALL, index(), name() -> "view A"
#[non_exhaustive] pub struct WorldView {
    pub camera: Camera2D,
    pub size: UVec2,                         // the image's, in pixels
    pub layers: ViewLayers,                  // the layers it draws: all of them by default
    pub clear: Color,                        // clear by default: the UI below shows through
}                                            // new(camera, size)
pub struct ViewLayers { /* 256 bits */ }     // ALL, NONE, only(layer), with, without, contains
pub struct WorldViews { /* private */ }      // RenderFrame::views: set(slot, view), get, iter, is_empty, clear
#[non_exhaustive] pub struct ViewImage {
    pub view: ViewSlot,
    pub rect: Rect,                          // in UI units; the image is stretched over it
    pub color: Color,                        // a tint; its alpha fades the image
    pub layer: u8, pub sort: SortMode,       // among the UI's draws
}                                            // new(view, rect)
impl RenderFrame { pub fn culling(&self, virtual_size: UVec2) -> WorldCulling; }
impl WorldCulling { pub fn shows(&self, layer: u8, bounds: Rect) -> bool; }
```

- **Two halves.** A system in the frame's `Camera` stage sets the view in
  a slot; the UI shows that slot's picture with `UiList::view_image`, or
  with the toolkit's `UiPass::world_view` (`ui.md`). The slot is all the
  two share, so a UI recorded in a tick shows a camera that moves every
  frame. `RenderFrame::clear` empties the slots: a view is set again each
  frame it is wanted.
- **What it draws:** everything of the frame's world that has a layer in
  its mask: sprites, texts, tile layers, particles and strips, in the
  world's own order. It is pixel-perfect, as the main camera is: its zoom
  is rounded to a whole number, at least 1. To show more of the world than
  `size` holds at zoom 1, make the image larger and its rectangle smaller,
  which leaves pixels out. Fractional zoom comes with the
  native-resolution camera (M18.6).
- **The main camera has no mask.** What only a view should show, such as
  a map's icons, goes where the main camera does not look: on a stage far
  from the game's world.
- **When it is drawn.** Before the output pass, in the slots' order, once
  a frame, however many images show it. A view that no image shows, or
  whose images are all outside their clips, is not drawn and costs
  nothing. An image of an empty slot, or of a view with a side of 0, is
  not drawn, and counts in `skipped`.
- **How its image blends.** The image holds premultiplied color (color
  already times its alpha), over a clear ground by default. So what is
  half transparent, or adds light, does to the UI under the image what it
  would do drawn there. A `Multiply` sprite darkens only what the view
  itself drew under it, never the UI. The image is sampled at its nearest
  pixel, and its corners snap as a UI sprite's do.
- **Pooled targets.** The images are render targets kept from frame to
  frame. A view takes one of exactly its size, whichever slot had it
  before, and none is made while the sizes stay the same. Those that no
  view needs are destroyed before others are made, so at most four are
  held. A view whose size changes every frame remakes its target each
  time: change the rectangle instead.
- **What it costs.** Each view is one more world pass: its own cull, sort,
  batches and draws. That is why there are at most four. A map of icons
  and lines is cheaper drawn as UI strips. Particles are packed once, and
  a run is drawn whole in every view that draws its layer.
- **Errors:** a view larger than the device's largest texture fails the
  render with `GfxError::TooLarge`, and the next frame draws again.

## Post-processing

Not built: M19.1 and M19.2 will build `RenderFrame::post` (ADR-0104),
from `docs/space-fleet-games.md`, G13.

- An ordered chain of full-screen passes between the world pass and the
  blit, alternating between two render targets at the world's resolution.
- M19.1: the fade, the tint and the color-grading table. M19.2: bloom
  (the bright pixels kept, shrunk through smaller targets, blurred and
  added back) and distortion (sprites drawn as offsets into a two-channel
  target, which the composite pass reads to shift where it samples the
  world).
- Each pass is a fixed program the engine owns, set by the game in
  `PostSettings`; a pass that is off costs nothing. Shaders written by a
  game wait for a decision of their own, as each would need an MSL twin.

## Lighting

Not built: M19.3 and M19.4 will build it (ADR-0104), from
`docs/space-fleet-games.md`, G14.

- Normal maps (images that store which way each pixel's surface faces),
  packed by the cook as a second set of atlas pages in the color pages'
  layout (M19.3, `assets-and-codecs.md`, "Normal maps").
- Point lights (a position, a radius, a color, an intensity) and
  directional lights in `RenderFrame` (M19.4). The sprite shader shades
  with a few lights a batch, chosen by distance, and turns each normal by
  the sprite's rotation. M19.4 decides between shading with every light at
  once (forward) and a separate buffer that collects light (deferred).
- The pass list's "lights, later" in "Responsibilities" is this.

## Performance targets

Measured on min-spec; see `docs/00-overview.md`.

- 10k sprites: sort + batch + upload ≤ 2 ms CPU; ≤ 30 draw calls with the
  sandbox atlases.
  - The CPU part before the upload is `SpriteBatcher`, public so that
    `nadir-bench` can time it without a GPU (`sprite_sort_batch`): the sort
    keys, the sort, the batches and the packed instances. The `Renderer`
    holds one; it adds the asset lookups and the upload.
- Tilemap: a 256×256 level visible at zoom 1 adds ≤ 1 ms CPU and ≤ 30 draw
  calls.
  - As built (M4.5), the draws hold by construction for 16-pixel tiles: at
    most 4 chunks a layer (a unit test sweeps the camera over such a
    level). The CPU work is the cull, O(chunks in view), and packing a
    chunk that changed: `tile_chunk_rebuild`, 3.3 µs for a full chunk on
    the i7-11800H.
- Zero heap allocations per frame in steady state.

## GPU timings

As built (M7.8, ADR-0060), for the profiler (M7.9):

- With `set_gpu_timing(true)`, on a device with `Caps::timer_queries`,
  each `render` times its passes with the device's timers: the world
  into the virtual image (`world`), and the output, the blit then the UI
  (`output`). Each timer stops whether its pass fails or not.
- A render's times are read back two renders later, while the GPU keeps
  up, so that reading never waits: `gpu_times()` gives those the last
  render read, oldest first, each with `renders_ago`. A ring of four slots
  holds two timers each, made at a slot's first render, and the world
  views' (below): a render reads the renders at least two before it whose
  timers all have results, then
  takes its slot, or is not timed while that slot still waits. A render
  that fails is not waited for.
- A time longer than the wall time since its render started is dropped,
  with a warning the first time: the GPU did the work after the render
  started and before the result came. llvmpipe (Mesa 26.1) times a
  context's first drawing at hours.
- `FrameStats` is unchanged: it says what this frame drew.
- Each world view drawn has a timer of its own since M15.5, in
  `GpuTimes::views` by its slot, `None` for a view not drawn. A slot of
  the ring makes a view's timer the first time it times that view.
- The facade turns the timing on in `App::run`'s loop under `dev`, and
  gives the profiler each time read back, for the frame of the render
  `renders_ago` back (M7.9, ADR-0061). On a headless context the
  results of this session's drivers came in pairs, two and three renders
  back.

## Tests

- **Unit:**
  - sort-key monotonicity (property test over random floats, including
    negatives and `-0.0`)
  - batching boundaries
  - chunk revisions (a chunk repacked only when its revision differs from
    the one it packed)
  - text layout (wrapping, alignment, kerning; M7.2: also markup, the
    fallback, and a property test that layout and measure agree)
  - `screen_to_world` round-trip
  - the UI (M7.3): each scale's space (bars, cropping, no output, the
    free scale's bounds), the pointer's mapping, clips inside clips and
    their edges, the list's order and views, the order of layers, depths
    and pushes, a text's glyphs by page, batches by view, culling, not
    ready, and both corners snapping (abutting edges, the pivot's
    rounding, flips, rotation, a glyph's width)
  - strips (M14.4): a straight strip's vertices, a right angle mitered, a
    turn just inside the miter limit mitered and one just past it beveled,
    a point in the place of the last left out, narrowing and fading, each
    thing that draws nothing (no width, too few points, a number that is
    not finite, vertices past `f32`'s range, a shape with no area), each
    shape's vertices, curves' segments and their closing, the snap of
    lines and fills across zero, the y-sort depth, the pass's order,
    placement, packing, placeholder and skipped strips, and no growth once
    warm; in the UI, strips among sprites in runs, on the unit and pixel
    grids, clipped and skipped
- **Headless (M14.4):** a line 1 pixel wide covering one row; a texture
  stretched, repeated, and its region's neighbor never showing; a strip
  loading skipped and a failed one's placeholder; each blend mode in
  linear light; a run of strips one draw, split by a mode, a texture or a
  sprite between them; a strip after the tiles and sprites of its depth,
  and the UI after it; and a UI strip cut to its clip
- **Golden:**
  - y-sort scene (character walking behind and in front of a tree)
  - tilemap with animated tiles at fixed `time` values
  - text alignment (`text_alignment`, M7.2: aligned lines over a panel, a
    wrapped and kerned paragraph, a color run, the fallback, both glyph
    modes, a text placed by its middle)
  - the UI pass (`ui_pass`, M7.3: pixel UI over a letterboxed image with
    odd bars, a clip through a glyph, a sprite cut at the image's corner,
    a later view at a free scale over it and the bars)
  - pixel-perfect upscale at 3 window sizes
  - blend modes (`blend_modes`, M13.5: each mode's sprites, texts and UI
    quads over a dark and a light background, their texels clear, half
    clear and opaque)
  - a burst of particles (`particle_burst`, M14.3: four additive
    particles of a two-frame clip, y-sorted in front of one sprite and
    behind a post that hides one; above, in layer 1, a particle at a
    fixed depth in front of a sprite at the same depth)
  - strips (M14.4): joins (`strip_joins`: a right angle and a zigzag
    mitered, a sharp V beveled, a line narrowing, a texture repeated),
    lines 1 pixel wide at zoom 1 (`strip_thin_lines`: across, down, at
    45° and 1 in 3, off the grid, a rectangle's outline, a right angle,
    and 3 wide), and curves and fills (`strip_arcs`: circles 1 and 3 wide,
    an arc with a texture stretched along it, a ring, a sector, a
    hexagon, a rectangle's outline, and a disc in the UI)
  - world views (M15.5): the facade's `world_views`, a panel of the UI
    toolkit with two of them (`docs/04-quality.md`)
  - debug draw primitives, once render's own debug draw is built (it is
    not yet)
- **Benchmarks:** sort+batch for 10k sprites; chunk rebuild
  (`tile_chunk_rebuild`, M4.5).
- As built (M5.16), the interface check has unit tests:
  - the included sources pass and declare all of their interface, and
    the files under `SHADER_DIR` are those included;
  - the reader finds declarations through comments, directives, joined
    lines, newlines of every kind, spacing, bodies, arrays, values and
    GLSL integers, and the raw lines of `#pragma`, `#error` and
    `#extension`; braces, or branches, that do not hold whole
    declarations are refused; and 4,000 inputs strung at random from a
    fixed seed never make it panic;
  - a moved, retyped or added attribute (`attribute` too, or one with
    another layout qualifier), a renamed sampler or block, a block in
    either shader, a sampler of another type, a plain uniform in either
    shader, a uniform struct, and a fragment output that is not one
    `out vec4` at location 0 and index 0, or `gl_FragColor` and
    `gl_FragData`, are refused, each saying what differs, once;
  - an edit inside the interface, every qualifier the reader passes
    over, an `#if` with the same declaration in each branch, varyings in
    a block, uniforms with values, and an attribute or sampler left out
    are taken.
- A GPU unit test checks that a reload destroys the program it replaces,
  and no other, and that a refused one destroys nothing; since M13.5,
  every pipeline of the sprite and text programs, and a reload whose
  multiply pipeline alone fails keeps all three; since M14.4, the strip
  program's too. These tests also check, with `Device::live_pipelines`,
  that the device holds the renderer's 12 pipelines and no more after
  each reload and each refusal. A unit
  test puts the define after the first line, whatever its newline, or at
  the end of a source of one line or none.
- The headless tests rebuild each program with its colors swapped, drawn
  from the next frame, then rebuild it from its files as they are, which
  brings the colors back; refuse sources that do not compile (each
  stage), do not link, or declare another interface (a moved attribute,
  a renamed sampler, a larger block), each drawing the last program
  after; and reload a sprite's texture, of another size, and a tile
  set's, drawn from the finish on, the sprite's old texture destroyed and
  a broken file keeping its texels.
- As built (M4.5), the unit tests cover the chunks' revisions, packing,
  culling, the uniform's words, the clock's wrap and the order of tile
  layers among sprites. The headless tests draw placement, a change, a
  replaced layer or store, empty, unknown and removed layers, texture
  states, culling, order and batch splits, animation and flips.
- As built (M7.8), the timing ring's unit tests, over a stand-in GPU:
  each render read back two renders later, a render not read before its
  results are there nor timed while its slot waits, several read
  together oldest first, a time past the wall clock dropped, a render that
  failed not waited for, and a reset. The headless tests time 200 sprites
  on llvmpipe, each render read back two later with both passes longer
  than 0, and a render that fails in its world pass, after which the
  next renders run their timers.
- As built (M7.3), the UI's headless tests draw pixel UI where its space
  says and cut at the image, a free scale from the output's corner over
  the bars, the UI unmoved by the camera, clips (one inside another, one
  scrolled out), a later view over an earlier one with texts in their
  place, texts with both programs after the world, a texture loading and
  a failed one, each texel on its pixels, and the world's and the UI's
  instances sharing a buffer that grows.
- As built (M13.5, ADR-0118), the blend modes' unit tests: a new sprite
  or text paints over with `Alpha`; a batch breaks at each change of mode
  and holds while it does not, the mode changing no order and a
  placeholder keeping it; a text's glyphs take its mode in either
  program; and the UI's batches are one mode each. The headless tests
  draw each mode over a background with texels clear, half clear and
  opaque, each pixel as the modes' formulas give it in linear light;
  count the batches of modes that alternate, run in groups, or are all
  one; and draw texts and the UI in their own modes.
- As built (M13.6, ADR-0119), culling's unit tests: the cull rect of a
  shaken view at zoom 2, and of zooms that round; an unturned sprite's
  box from its pivot and flips; a turned one's; a property test that the
  box is the smallest round the corners the shader draws, for 5,000
  sprites of any size, pivot, flip and turn; and the text pass leaving
  out the glyphs that miss the rect or only touch it, still laying out a
  text wholly out of view, never culling the UI's texts, and not looking
  up a culled glyph's page. The headless tests draw 1,200 sprites that
  touch the cull rect from outside, at zooms 1 to 3 with a shake of a
  fraction of a pixel, and find no pixel lit, then one a pixel into the
  view lit; and count a world text's culled glyphs while the UI's text
  is drawn. The facade's tests (`glue.rs`, `debug_ui.rs`) extract a
  sprite over each edge of the default view and a quarter of a pixel out,
  and cull one a pixel out on each side and one that touches the cull
  rect; cull turned bars by the turn of their entity, their sprite or
  both, and a child where its parent draws it; follow the camera, its
  zoom and its shake as the frame's `Camera` stage sets them; take the
  virtual resolution the renderer is made with over a game's
  `VirtualResolution`; and show the counts in F1. The sandbox's test
  draws only what the field's 480 × 270 view overlaps, and nadir-bench's
  `facade_cull_50k` times a frame of 50,000 sprites, about 1% in view.
- As built (M15.5, ADR-0132), the world views' unit tests: the layer
  mask, the slots, the culling by camera and views, the target pool
  (reuse by size in any slot, freeing before making, errors), images
  among the UI's draws, their packing and clips, and each view's timer. On
  a GPU: the targets held from frame to frame, none made while the sizes
  stay the same, and all of them destroyed. The headless tests draw a
  view masked to one layer over every kind of thing the world has; 330
  sprites, tiles, texts, particles and strips from three places, each
  view's image equal, pixel for pixel, to what the main camera draws from
  there, with the world and the UI as they are without views; an image
  the right way up, scaled, clipped and clear where empty; its blending,
  ground and tint over the UI; a view nothing shows, not drawn; a view too
  large for the device; and the views' times on the GPU, as views come
  and go. The facade's steady-frame test draws one, and allocates
  nothing.
