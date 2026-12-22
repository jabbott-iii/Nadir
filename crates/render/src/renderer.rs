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

//! The renderer: draws a frame's sprites, texts, tile layers, particles
//! and strips into the virtual image, and into the image of each world view
//! the UI shows, scales the virtual image up into the output, then draws
//! the UI on it.

use std::array;
use std::mem;
use std::time::Instant;

use nadir_assets::{AssetServer, LoadState};
use nadir_core::{IRect, IVec2, LinearColor, UVec2, Vec2};
use nadir_gfx::{
    BlendMode, BufferDesc, BufferId, BufferKind, BufferUsage, Device, GfxError, PassTarget,
    PipelineDesc, PipelineId, RenderTargetId, Sampler, ShaderSource, TextureFormat, TextureId,
    TimerId, Topology, VertexLayout, VertexStep,
};

use crate::batcher::Pipe;
use crate::chunks::{self, ChunkDraw, Step, TileCache};
use crate::glyphs::{Server, TextPass};
use crate::shader::{BLIT, Interface, Program, SPRITE, STRIP, TEXT, TILE_CHUNK, packed};
use crate::sort::sortable_bits;
use crate::strip::{STRIP_VERTEX_FLOATS, StripPass};
use crate::timing::{GpuTimes, TimerRing};
use crate::ui::{Paint, UiPass};
use crate::view::{self, Upscale, View, WorldToScreen};
use crate::views::{Shown, TargetPool, premultiplied};
use crate::{
    Camera2D, MAX_WORLD_VIEWS, RenderError, RenderFrame, SPRITE_INSTANCE_FLOATS, SortMode,
    SpriteBatcher, SpriteBlend, Texture, TileLayers, UiScale, UiSpace, ViewLayers, ViewSlot,
    WorldView,
};

/// How the renderer draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderConfig {
    /// The size of the virtual image the world is drawn into, in pixels.
    /// The image is then scaled up into the output by a whole factor
    /// (pixel-perfect mode).
    pub virtual_resolution: UVec2,
}

/// Where a frame is shown: the window, or a render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// The target. It must be [`TextureFormat::Rgba8Srgb`], as the window
    /// is.
    pub target: PassTarget,
    /// Its size in pixels: for the window, its drawable size.
    pub size: UVec2,
}

/// What a frame drew. Its draw calls into the virtual image are `batches`
/// and `chunks`, into the images of world views `view_draws`, and onto the
/// output the blit and `ui_batches`.
///
/// The counts of the world's sprites, tiles, texts, glyphs, particles and
/// strips are of the virtual image alone: what a world view draws again is
/// only in `view_draws`, and in `skipped` where its texture is not ready.
///
/// Every field is public, and more come with later tasks: a struct
/// literal of it breaks when one does (ADR-0123).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    /// The sprites of the world drawn.
    pub sprites: u32,
    /// The sprites, the glyphs of texts laid out, the particles and the
    /// strips, of the world and of the UI, not drawn because their texture
    /// is not ready:
    /// still loading, failed with no placeholder to show
    /// ([`OnFailure::Nothing`](nadir_assets::OnFailure)), or unknown to the
    /// asset server. One that a world view would show counts again for that
    /// view. The UI's images of world views the frame does not set, or whose
    /// image has no pixels, are counted too.
    pub skipped: u32,
    /// The draws of the world's sprites, texts' glyphs, runs of particles
    /// and runs of strips.
    pub batches: u32,
    /// The tiles drawn, of every tile layer.
    pub tiles: u32,
    /// The instanced draws of tiles: one for each chunk drawn.
    pub chunks: u32,
    /// The world's texts laid out and drawn, glyphs not ready aside.
    pub texts: u32,
    /// The glyphs drawn, of every text of the world: each a quad, as a
    /// sprite is.
    pub glyphs: u32,
    /// The glyphs of the world's texts not drawn because their quad misses
    /// the camera's view: it does not overlap the camera's
    /// [`cull_rect`](crate::Camera2D::cull_rect). A text wholly outside the
    /// view is still laid out, and counted in `texts`.
    pub culled_glyphs: u32,
    /// The texts of the world and of the UI not drawn: their font, its
    /// atlas or its sprite not ready, not loaded, or not the font's.
    pub skipped_texts: u32,
    /// The particles drawn, of every run of [`RenderFrame::particles`]
    /// whose texture is ready: each a quad, as a sprite is.
    pub particles: u32,
    /// The strips of the world drawn, of [`RenderFrame::strips`]: those
    /// whose texture is ready.
    pub strips: u32,
    /// The UI's sprites drawn: not those wholly outside their view's clip.
    pub ui_sprites: u32,
    /// The UI's glyphs drawn: not those wholly outside their view's clip.
    pub ui_glyphs: u32,
    /// The UI's texts laid out, glyphs not ready or cut aside.
    pub ui_texts: u32,
    /// The draws of the UI's sprites, glyphs, strips and images of world
    /// views onto the output.
    pub ui_batches: u32,
    /// The UI's strips drawn: not those wholly outside their view's clip.
    pub ui_strips: u32,
    /// The UI's images of world views drawn: not those wholly outside their
    /// view's clip.
    pub ui_views: u32,
    /// The world views drawn, each into its image once: those of
    /// [`RenderFrame::views`] that an image of `ui_views` shows.
    pub views: u32,
    /// The draws into the world views' images, chunks of tiles included.
    pub view_draws: u32,
}

/// Draws with `draw`, timed by `timer` if there is one. The timer stops
/// whether the drawing fails or not, so that the next frame can run one.
fn timed<T>(
    device: &mut Device,
    timer: Option<TimerId>,
    draw: impl FnOnce(&mut Device) -> Result<T, RenderError>,
) -> Result<T, RenderError> {
    let Some(timer) = timer else {
        return draw(device);
    };
    device.begin_timer(timer)?;
    let drawn = draw(device);
    let ended = device.end_timer();
    let drawn = drawn?;
    ended?;
    Ok(drawn)
}

/// The unit quad, as a triangle strip: (0, 0) to (1, 1).
const QUAD: [f32; 8] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0];

/// The blit's quad, as a triangle strip: clip-space corners, then texture
/// coordinates. GL stores a render target from its bottom row, so the
/// bottom of clip space (y = -1) samples v = 0.
const BLIT_QUAD: [f32; 16] = [
    -1.0, -1.0, 0.0, 0.0, //
    1.0, -1.0, 1.0, 0.0, //
    -1.0, 1.0, 0.0, 1.0, //
    1.0, 1.0, 1.0, 1.0,
];

/// The most attributes a vertex buffer slot of a program has room for: as
/// many as OpenGL 3.3 has in all.
const ATTRIBUTES: usize = 16;

/// The instances the buffer holds at first. It grows by doubling, and
/// never shrinks.
const FIRST_CAPACITY: usize = 256;

/// The strips' vertices their buffer holds at first. It grows by doubling,
/// and never shrinks.
const FIRST_STRIP_CAPACITY: usize = 1024;

/// A tile layer of the frame that draws at least one chunk.
#[derive(Clone, Copy, Debug)]
struct ReadyLayer {
    /// Its layer and depth, as the high bits of a sprite's sort key.
    layer: u8,
    depth: u32,
    /// Its place among the frame's tile layers.
    submission: u32,
    texture: TextureId,
    uniform: [u32; 12],
    /// Its draws, in `WorldPass::chunk_draws`.
    first: u32,
    end: u32,
}

/// A run of particles of the frame whose texture is ready.
#[derive(Clone, Copy, Debug)]
struct ReadyRun {
    /// Its layer and depth, as the high bits of a sprite's sort key.
    layer: u8,
    depth: u32,
    texture: TextureId,
    /// Whether its texture failed, and it shows the placeholder.
    placeholder: bool,
    blend: SpriteBlend,
    /// Its instances, counted from the first particle's.
    start: u32,
    count: u32,
}

/// A run of the world's strips drawn in one draw: one texture and blend
/// mode, with nothing between them.
#[derive(Clone, Copy, Debug)]
struct StripRun {
    texture: TextureId,
    blend: SpriteBlend,
    /// Its vertices, in the world's strips' packed ones.
    start: u32,
    count: u32,
    /// The strips in it.
    strips: u32,
}

/// What an [`Insert`] is, in the order they go at one layer and depth:
/// tiles before the sprites, then particles and strips after them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum InsertKind {
    Tiles,
    Particles,
    Strip,
}

/// A tile layer, a run of particles or a strip, to place among the sprites.
#[derive(Clone, Copy, Debug)]
struct Insert {
    layer: u8,
    depth: u32,
    kind: InsertKind,
    /// Its place among those of its kind, layer and depth.
    order: u32,
}

/// The program a pass has bound last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bound {
    Nothing,
    /// The sprite or text program, in a blend mode.
    Pipe(Pipe),
    Tiles,
    /// The sprite program, for the images of world views.
    Image,
}

/// What a frame draws from.
#[derive(Clone, Copy)]
struct World<'a> {
    assets: &'a AssetServer,
    tiles: &'a TileLayers,
    frame: &'a RenderFrame,
}

/// How one camera takes the world: into an image of `size` pixels.
#[derive(Clone, Copy)]
struct Shot<'a> {
    camera: &'a Camera2D,
    size: UVec2,
    layers: ViewLayers,
    /// Whether the sprites and strips the camera misses are left out, as
    /// its glyphs are.
    culled: bool,
}

/// The world as one camera draws it, the main one or a world view's:
/// planned and packed on the CPU, for a pass into the camera's image. Its
/// lists are reused from frame to frame.
struct WorldPass {
    batcher: SpriteBatcher<TextureId>,
    strips: StripPass<TextureId>,
    /// The strips in runs, each one draw.
    strip_runs: Vec<StripRun>,
    ready: Vec<ReadyLayer>,
    chunk_draws: Vec<ChunkDraw>,
    /// The frame's runs of particles whose texture is ready.
    ready_runs: Vec<ReadyRun>,
    /// The ready layers, runs and strips, in the order they are drawn.
    inserts: Vec<Insert>,
    /// (Position among the sprites, step) of each ready layer, run of
    /// particles and run of strips.
    positions: Vec<(u32, Step<(TextureId, Pipe)>)>,
    steps: Vec<Step<(TextureId, Pipe)>>,
    /// The `Camera` uniform.
    uniform: [f32; 4],
    /// What was not drawn because its texture is not ready.
    skipped: u32,
    /// Where its sprites and glyphs start in the instance buffer.
    first_instance: usize,
    /// Where its strips' vertices start in theirs.
    first_vertex: usize,
}

/// What a pass of the world drew, besides the sprites and glyphs its
/// batcher counts.
#[derive(Clone, Copy, Debug, Default)]
struct WorldDrawn {
    batches: u32,
    particles: u32,
    strips: u32,
    tiles: u32,
    chunks: u32,
}

/// The macro the multiply pipelines' sources define: their fragment
/// shaders mix the color toward white by its alpha (ADR-0118).
const MULTIPLY_DEFINE: &str = "#define NADIR_MULTIPLY\n";

/// A program's pipelines, one in each [`SpriteBlend`] (alpha, additive,
/// then multiply), from the same sources.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Modes([PipelineId; 3]);

impl Modes {
    /// The pipeline of `blend`.
    fn get(&self, blend: SpriteBlend) -> PipelineId {
        let [alpha, additive, multiply] = self.0;
        match blend {
            SpriteBlend::Alpha => alpha,
            SpriteBlend::Additive => additive,
            SpriteBlend::Multiply => multiply,
        }
    }
}

/// The 2D renderer.
///
/// Each frame, [`Renderer::render`] draws the sprites, texts and tile
/// layers into a render target of the virtual resolution: the sprites and
/// the texts' glyphs sorted by layer and depth and batched by texture,
/// program and [`SpriteBlend`], each tile layer at its own layer and depth
/// among them, a chunk at a time. It draws them again, as each world view
/// the UI shows sees them, into a render target of the view's size. It then
/// scales the first image up into the output by the largest whole factor
/// that fits, with bars in the clear color around it, and draws the frame's
/// [`UiList`](crate::UiList) on the output, at its resolution.
pub struct Renderer {
    virtual_size: UVec2,
    sprite: Modes,
    tile_chunk: PipelineId,
    blit: PipelineId,
    text: Modes,
    strip: Modes,
    /// The sprite program, for the images of world views, whose colors are
    /// multiplied by their alpha already.
    view_image: PipelineId,
    quad: BufferId,
    blit_quad: BufferId,
    /// The main camera's sprites and glyphs, the particles, the UI's quads,
    /// then each world view's sprites and glyphs.
    instances: BufferId,
    /// Instances the buffer holds.
    capacity: usize,
    /// The main camera's strips' vertices, the UI's, then each world
    /// view's.
    strip_vertices: BufferId,
    /// Vertices the buffer holds.
    strip_capacity: usize,
    /// The virtual image.
    world: RenderTargetId,
    main: WorldPass,
    /// The world views, by slot, and the images they are drawn into.
    views: [WorldPass; MAX_WORLD_VIEWS],
    targets: TargetPool<RenderTargetId>,
    texts: TextPass<TextureId>,
    ui: UiPass<TextureId>,
    tiles: TileCache,
    /// The instances of a run of particles whose texture failed, with the
    /// uv of all of its placeholder.
    placeholder_instances: Vec<f32>,
    /// Whether the passes are timed on the GPU.
    gpu_timing: bool,
    timing: TimerRing<TimerId>,
}

impl Renderer {
    /// Makes the renderer's pipelines, buffers and virtual image.
    ///
    /// # Errors
    ///
    /// [`RenderError::BadConfig`] for an empty virtual resolution, and
    /// [`RenderError::Gfx`] if the device refuses, for instance a virtual
    /// resolution over [`nadir_gfx::Caps::max_texture_size`].
    pub fn new(device: &mut Device, config: &RenderConfig) -> Result<Self, RenderError> {
        let virtual_size = config.virtual_resolution;
        if virtual_size.x == 0 || virtual_size.y == 0 {
            return Err(RenderError::BadConfig("the virtual resolution is empty"));
        }

        let sprite = pipelines(device, &SPRITE, SPRITE.source())?;
        let tile_chunk = pipeline(device, &TILE_CHUNK, TILE_CHUNK.blend, TILE_CHUNK.source())?;
        let blit = pipeline(device, &BLIT, BLIT.blend, BLIT.source())?;
        let text = pipelines(device, &TEXT, TEXT.source())?;
        let strip = pipelines(device, &STRIP, STRIP.source())?;
        let view_image = view_image_pipeline(device, SPRITE.source())?;

        let quad = device.create_buffer(&BufferDesc {
            label: "unit quad",
            kind: BufferKind::Vertex,
            usage: BufferUsage::Static,
            size: size_of_val(&QUAD),
        })?;
        device.write_buffer(quad, 0, &QUAD)?;
        let blit_quad = device.create_buffer(&BufferDesc {
            label: "blit quad",
            kind: BufferKind::Vertex,
            usage: BufferUsage::Static,
            size: size_of_val(&BLIT_QUAD),
        })?;
        device.write_buffer(blit_quad, 0, &BLIT_QUAD)?;
        let instances = instance_buffer(device, FIRST_CAPACITY)?;
        let strip_vertices = strip_buffer(device, FIRST_STRIP_CAPACITY)?;
        let world = device.create_render_target(virtual_size, TextureFormat::Rgba8Srgb)?;
        Ok(Self {
            virtual_size,
            sprite,
            tile_chunk,
            blit,
            text,
            strip,
            view_image,
            quad,
            blit_quad,
            instances,
            capacity: FIRST_CAPACITY,
            strip_vertices,
            strip_capacity: FIRST_STRIP_CAPACITY,
            world,
            main: WorldPass::new(),
            views: array::from_fn(|_| WorldPass::new()),
            targets: TargetPool::new(),
            texts: TextPass::new(),
            ui: UiPass::new(),
            tiles: TileCache::default(),
            placeholder_instances: Vec::new(),
            gpu_timing: false,
            timing: TimerRing::new(),
        })
    }

    /// Times the passes of each [`Renderer::render`] on the GPU, or stops:
    /// off at first. On a device without
    /// [`Caps::timer_queries`](nadir_gfx::Caps::timer_queries) nothing is
    /// timed.
    ///
    /// Each render's times are read back by a later render, two later
    /// while the GPU keeps up, so that reading never waits for the GPU:
    /// [`Renderer::gpu_times`]. A render is not timed while the GPU has not
    /// done the work of the one four renders before it. Timing makes the
    /// device's timers at its first renders, two a render for four renders,
    /// and one more for each world view those draw, which the device keeps
    /// until it is dropped. Stopping forgets the renders that wait.
    ///
    /// A device runs one timer at a time: while timing is on, a timer of
    /// the caller's running around `render` makes it fail with
    /// [`GfxError::FrameOrder`].
    pub fn set_gpu_timing(&mut self, on: bool) {
        if !on {
            self.timing.reset();
        }
        self.gpu_timing = on;
    }

    /// Whether the passes are timed on the GPU: [`Renderer::set_gpu_timing`].
    pub fn gpu_timing(&self) -> bool {
        self.gpu_timing
    }

    /// The GPU's times over the passes of earlier renders that the last
    /// [`Renderer::render`] read back, oldest first: none while timing is
    /// off ([`Renderer::set_gpu_timing`]), on a device without timer
    /// queries, and when no render had all its results yet. Each says how
    /// many renders back it was drawn ([`GpuTimes::renders_ago`]).
    ///
    /// A time longer than the time that passed since its render started is
    /// the driver's mistake (llvmpipe gives one for a context's first
    /// drawing), and is dropped, with a warning the first time.
    pub fn gpu_times(&self) -> &[GpuTimes] {
        self.timing.read()
    }

    /// Builds `program` again from `source`, for shaders edited while the
    /// game runs: the next [`Renderer::render`] draws with it, and the
    /// program it replaces is destroyed. Call it between frames, or in one
    /// before `render`. The sprite, text and strip programs have a pipeline
    /// in each [`SpriteBlend`], and the sprite program one more for the
    /// images of world views, all rebuilt: the multiply one from `source`
    /// with `#define NADIR_MULTIPLY` added after its first line, the
    /// `#version` line (ADR-0118), so that a driver's log of that
    /// pipeline counts the lines after the first one more than the file
    /// does.
    ///
    /// The sources may change anything but the program's interface, which
    /// the sources it was compiled with declare, its files under
    /// [`SHADER_DIR`](crate::SHADER_DIR) as they were:
    ///
    /// - each `in` variable of the vertex shader is one of the program's
    ///   attributes, with its location and no other layout qualifier, its
    ///   type and its name;
    /// - each uniform block, in either shader, is one of its blocks, whose
    ///   members must stay as they are: the device checks a block by its
    ///   size alone;
    /// - each other uniform is one of its samplers, a `sampler2D`, or has a
    ///   value of its own (`= …`);
    /// - the fragment shader has one output, an `out vec4` at location 0
    ///   and index 0, and writes no `gl_FragColor` or `gl_FragData`.
    ///
    /// An attribute, a block or a sampler the sources leave out is taken.
    /// The declarations are read as written, before a macro is expanded or
    /// a branch of an `#if` chosen: a declaration a macro makes is not
    /// seen, and every branch is read. Sources whose braces do not pair up,
    /// or whose branches do not each hold whole declarations, are refused.
    ///
    /// The renderer reads no file: the caller reads the sources, and gives
    /// them here. A device without Metal reads only the GLSL.
    ///
    /// # Errors
    ///
    /// [`RenderError::Gfx`] with [`GfxError::Interface`] saying what differs
    /// when the sources declare another interface, or a uniform block of
    /// another size; with [`GfxError::Shader`] and the driver's log when
    /// they do not compile or link; with another [`GfxError`] when the
    /// device refuses a call. The renderer keeps the program it had, and
    /// the next frame draws as the last did.
    pub fn reload_program(
        &mut self,
        device: &mut Device,
        program: Program,
        source: ShaderSource<'_>,
    ) -> Result<(), RenderError> {
        let interface = program.interface();
        interface
            .check(source.glsl_vs, source.glsl_fs)
            .map_err(|reason| GfxError::Interface {
                label: interface.name.to_string(),
                reason,
            })?;
        match program {
            Program::Sprite => {
                let view_image = view_image_pipeline(device, source)?;
                let rebuilt = match pipelines(device, interface, source) {
                    Ok(rebuilt) => rebuilt,
                    Err(error) => {
                        device.destroy(view_image);
                        return Err(error);
                    }
                };
                for old in mem::replace(&mut self.sprite, rebuilt).0 {
                    device.destroy(old);
                }
                device.destroy(mem::replace(&mut self.view_image, view_image));
            }
            Program::Text => {
                let rebuilt = pipelines(device, interface, source)?;
                for old in mem::replace(&mut self.text, rebuilt).0 {
                    device.destroy(old);
                }
            }
            Program::Strip => {
                let rebuilt = pipelines(device, interface, source)?;
                for old in mem::replace(&mut self.strip, rebuilt).0 {
                    device.destroy(old);
                }
            }
            Program::TileChunk => {
                let rebuilt = pipeline(device, interface, interface.blend, source)?;
                device.destroy(mem::replace(&mut self.tile_chunk, rebuilt));
            }
            Program::Blit => {
                let rebuilt = pipeline(device, interface, interface.blend, source)?;
                device.destroy(mem::replace(&mut self.blit, rebuilt));
            }
        }
        Ok(())
    }

    /// Draws `frame` into `output`, with the tile layers its
    /// [`TileLayerDraw`](crate::TileLayerDraw)s name in `tiles`. Call it
    /// inside a frame of the device (`begin_frame` and `end_frame`, or their
    /// offscreen forms).
    ///
    /// Each text is laid out in its [`Font`](crate::Font), whose atlas file
    /// and pages it finds by their paths in `assets`: a text whose font or
    /// atlas is not ready is not drawn, nor a glyph whose page is not. A
    /// font whose atlas or page is not loaded at all, or whose atlas has no
    /// sprite of its name or too few frames, is logged once; so is each
    /// character a font lacks, which draws the font's fallback. A glyph on
    /// a page that failed shows the placeholder, as a sprite does, with the
    /// sprite program. A glyph of the world's texts whose quad misses the
    /// camera's view, its [`cull_rect`](crate::Camera2D::cull_rect), is
    /// left out before its page is looked up, and counted in
    /// [`FrameStats::culled_glyphs`]. Sprites are drawn wherever they are:
    /// skipping those the view misses is up to whoever pushes them, as the
    /// facade's extraction does. In a frame with world views, the sprites
    /// and strips the camera misses are left out here, not counted, as they
    /// may have been pushed for a view.
    ///
    /// Each run of the frame's particles is drawn at its sort key: after
    /// the sprites and texts of its layer and depth, its depth the run's y
    /// when it is y-sorted ([`ParticleRun::y`](crate::ParticleRun::y)).
    /// Its particles are drawn as they were packed, none moved to a whole
    /// pixel, and are counted in [`FrameStats::particles`]. A run whose
    /// texture is still loading is not drawn, and its particles are
    /// counted in `skipped`; one whose texture failed shows all of its
    /// placeholder on each particle, as a sprite does. Culling the pools
    /// the view misses is up to whoever packs them, as for sprites.
    ///
    /// Each strip of the frame is drawn at its sort key: after the sprites,
    /// texts and particles of its layer and depth, its depth the y of its
    /// first point when it is y-sorted. It moves as a whole onto the pixel
    /// grid, by the offset that puts its first point on the center of a
    /// virtual pixel, for a line, or on a whole one, for a fill
    /// ([`StripShape`](crate::StripShape), ADR-0124). Runs of strips of one texture
    /// and blend mode with nothing between them are one draw. A strip whose
    /// texture is not ready is not drawn, and is counted in `skipped`; one
    /// whose texture failed shows all of its placeholder, as a sprite does.
    ///
    /// Sprites whose texture is still loading are not drawn. A texture that
    /// failed to load shows its placeholder, all of it, whatever the
    /// sprite's `uv`, when the server shows placeholders
    /// ([`OnFailure::Placeholder`](nadir_assets::OnFailure)); otherwise its
    /// sprites are not drawn either. Tile layers do the same with their tile
    /// set's texture, every tile showing all of a placeholder.
    ///
    /// A tile layer that is not in `tiles` is not drawn. The renderer keeps
    /// each chunk of a layer on the GPU once the view has shown it, packs it
    /// again only after one of its tiles changes, and frees a layer's chunks
    /// at the first frame after it leaves `tiles`.
    ///
    /// The UI is drawn last, on the output, in the order its
    /// [`UiList`](crate::UiList) says, each sprite, text and strip in its
    /// view's [`UiSpace`] for an output of `output.size` and cut to its
    /// clip; its textures and fonts are found as the world's are.
    ///
    /// Each world view of [`RenderFrame::views`] that an image of the UI
    /// shows is drawn into an image of its size, in the slots' order: what
    /// of the frame's world its camera sees, on its layers, in the order
    /// and by the rules above. A run of particles is drawn whole in each
    /// view that draws its layer. A view that no image shows, or whose
    /// images are all outside their clips, costs nothing. The images come
    /// from a pool the views share, by their size: one is made when none
    /// held is as large as a view needs, and one that a frame does not use
    /// is destroyed.
    ///
    /// # Errors
    ///
    /// [`RenderError::Gfx`] if the device refuses a call, for instance a
    /// world view's image over [`nadir_gfx::Caps::max_texture_size`].
    pub fn render(
        &mut self,
        device: &mut Device,
        assets: &AssetServer,
        tiles: &TileLayers,
        frame: &RenderFrame,
        output: Output,
    ) -> Result<FrameStats, RenderError> {
        let timers = if self.gpu_timing && device.caps().timer_queries {
            self.timing.begin_render(device, Instant::now())?
        } else {
            None
        };
        let [world_timer, output_timer] = match timers {
            Some([world, output]) => [Some(world), Some(output)],
            None => [None, None],
        };
        let textures = assets.assets::<Texture>();
        let texture = |handle| {
            let textures = textures?;
            let texture = textures.get(handle)?;
            let failed = textures.state(handle) == Some(LoadState::Failed);
            Some((texture.id(), failed))
        };
        self.tiles.evict(device, tiles);
        let world = World {
            assets,
            tiles,
            frame,
        };
        let shot = Shot {
            camera: &frame.camera,
            size: self.virtual_size,
            layers: ViewLayers::ALL,
            culled: !frame.views.is_empty(),
        };
        self.main.plan(
            device,
            &mut self.tiles,
            &mut self.texts,
            world,
            shot,
            texture,
        )?;
        let mut stats = self.main.batcher.stats();
        stats.skipped = self.main.skipped;
        stats.texts = self.texts.texts;
        stats.culled_glyphs = self.texts.culled_glyphs;
        stats.skipped_texts = self.texts.skipped_texts;
        // The world's glyphs are packed: the text pass lays out the UI's
        // next, then each view's, its logs once a font and character for
        // all of them.
        self.texts.build(frame.ui.texts(), &Server(assets));
        let set = ViewSlot::ALL.map(|slot| {
            let view = frame.views.get(slot);
            view.is_some_and(|view| view.size.x > 0 && view.size.y > 0)
        });
        self.ui.build(
            &frame.ui,
            &self.texts.quads,
            self.virtual_size,
            output.size,
            set,
            texture,
        );
        stats.skipped = stats
            .skipped
            .saturating_add(self.texts.skipped_glyphs)
            .saturating_add(self.ui.skipped);
        stats.skipped_texts += self.texts.skipped_texts;
        stats.ui_sprites = self.ui.sprites;
        stats.ui_glyphs = self.ui.glyphs;
        stats.ui_strips = self.ui.strips;
        stats.ui_views = self.ui.images;
        stats.ui_texts = self.texts.texts;

        // The views the UI shows, by slot.
        let shown = ViewSlot::ALL.map(|slot| {
            let view = frame.views.get(slot);
            view.filter(|_| self.ui.shown[slot.index()])
        });
        self.targets.fit(
            shown.map(|view| view.map(|view| view.size)),
            device,
            Device::destroy,
            |device, size| device.create_render_target(size, TextureFormat::Rgba8Srgb),
        )?;
        for (pass, view) in self.views.iter_mut().zip(shown) {
            let Some(view) = view else {
                continue;
            };
            let shot = Shot {
                camera: &view.camera,
                size: view.size,
                layers: view.layers,
                culled: true,
            };
            pass.plan(
                device,
                &mut self.tiles,
                &mut self.texts,
                world,
                shot,
                texture,
            )?;
            stats.skipped = stats.skipped.saturating_add(pass.skipped);
        }

        let particles = self.write_instances(device, frame, shown)?;
        self.write_strips(device, shown)?;

        let clear = frame.clear.to_linear();
        let drawn = timed(device, world_timer, |device| {
            self.draw_world(device, &self.main, particles, self.world, clear)
        })?;
        stats.batches = drawn.batches;
        stats.particles = drawn.particles;
        stats.strips = drawn.strips;
        stats.tiles = drawn.tiles;
        stats.chunks = drawn.chunks;
        for (slot, view) in ViewSlot::ALL.into_iter().zip(shown) {
            let (Some(view), Some(target)) = (view, self.targets.get(slot)) else {
                continue;
            };
            let timer = match timers {
                Some(_) => self.timing.view_timer(device, slot)?,
                None => None,
            };
            let pass = &self.views[slot.index()];
            let clear = premultiplied(view.clear);
            let drawn = timed(device, timer, |device| {
                self.draw_world(device, pass, particles, target, clear)
            })?;
            stats.views += 1;
            stats.view_draws += drawn.batches + drawn.chunks;
        }
        timed(device, output_timer, |device| {
            let upscale = self.upscale(output.size);
            let mut pass = device.begin_pass(output.target, Some(clear))?;
            pass.set_viewport(upscale.rect);
            pass.set_pipeline(self.blit)?;
            pass.set_vertex_buffer(0, self.blit_quad, 0)?;
            pass.set_texture(0, self.world, Sampler::NearestClamp)?;
            pass.draw(0..4, 0..1)?;

            if !self.ui.batches.is_empty() {
                // The UI is packed in output pixels: one camera for all of
                // it, each view's clip a scissor.
                let side = |side: u32| i32::try_from(side).unwrap_or(i32::MAX);
                let pixels = IVec2::new(side(output.size.x), side(output.size.y));
                pass.set_viewport(IRect::new(IVec2::ZERO, pixels));
                let size = output.size.as_vec2();
                pass.set_uniforms(0, &[2.0 / size.x, -2.0 / size.y, -1.0, 1.0])?;
                // The UI's instances follow the particles', and its strips'
                // vertices the main camera's, each fewer than u32::MAX.
                let base = (particles + frame.particles.len()) as u32;
                let strip_base = self.main.vertices() as u32;
                let mut bound = Bound::Nothing;
                let mut view = None;
                for batch in &self.ui.batches {
                    if view != Some(batch.view) {
                        pass.set_scissor(self.ui.scissor(batch.view));
                        view = Some(batch.view);
                    }
                    stats.ui_batches += 1;
                    let (texture, pipe) = match batch.paint {
                        Paint::Texture(texture, pipe) => (texture, pipe),
                        Paint::View(slot) => {
                            if bound != Bound::Image {
                                pass.set_pipeline(self.view_image)?;
                                pass.set_vertex_buffer(0, self.instances, 0)?;
                                pass.set_vertex_buffer(1, self.quad, 0)?;
                                bound = Bound::Image;
                            }
                            // Every view an image shows has a target.
                            if let Some(target) = self.targets.get(slot) {
                                pass.set_texture(0, target, Sampler::NearestClamp)?;
                                let start = base + batch.start;
                                pass.draw(0..4, start..start + batch.count)?;
                            }
                            continue;
                        }
                    };
                    if bound != Bound::Pipe(pipe) {
                        pass.set_pipeline(self.pipeline_of(pipe))?;
                        if let Pipe::Strip(_) = pipe {
                            pass.set_vertex_buffer(0, self.strip_vertices, 0)?;
                        } else {
                            pass.set_vertex_buffer(0, self.instances, 0)?;
                            pass.set_vertex_buffer(1, self.quad, 0)?;
                        }
                        bound = Bound::Pipe(pipe);
                    }
                    pass.set_texture(0, texture, Sampler::NearestClamp)?;
                    if let Pipe::Strip(_) = pipe {
                        let start = strip_base + batch.start;
                        pass.draw(start..start + batch.count, 0..1)?;
                    } else {
                        let start = base + batch.start;
                        pass.draw(0..4, start..start + batch.count)?;
                    }
                }
            }
            Ok(())
        })?;
        self.timing.end_render();
        Ok(stats)
    }

    /// Writes the frame's instances, growing their buffer first when it is
    /// too small: the main camera's sprites and glyphs, the particles, the
    /// UI's quads, then those of the views `shown`. Returns where the
    /// particles start.
    fn write_instances(
        &mut self,
        device: &mut Device,
        frame: &RenderFrame,
        shown: [Option<&WorldView>; MAX_WORLD_VIEWS],
    ) -> Result<usize, RenderError> {
        self.main.first_instance = 0;
        let particles = self.main.instances();
        let ui = particles + frame.particles.len();
        let mut count = ui + self.ui.packed.len() / SPRITE_INSTANCE_FLOATS;
        for pass in drawn_passes(&mut self.views, shown) {
            pass.first_instance = count;
            count += pass.instances();
        }
        if count > self.capacity {
            let capacity = count.next_power_of_two().max(self.capacity * 2);
            let instances = instance_buffer(device, capacity)?;
            device.destroy(self.instances);
            self.instances = instances;
            self.capacity = capacity;
        }
        let write = |device: &mut Device, first: usize, instances: &[f32]| {
            if instances.is_empty() {
                return Ok(());
            }
            device.write_buffer(self.instances, first * SPRITE_INSTANCE_FLOATS, instances)
        };
        write(device, 0, self.main.batcher.instances())?;
        write(device, particles, frame.particles.instances())?;
        write(device, ui, &self.ui.packed)?;
        for pass in drawn_passes(&mut self.views, shown) {
            write(device, pass.first_instance, pass.batcher.instances())?;
        }
        if !frame.particles.is_empty() {
            self.write_placeholder_runs(device, frame, particles)?;
        }
        Ok(particles)
    }

    /// Writes the frame's strips' vertices, growing their buffer first when
    /// it is too small: the main camera's, the UI's, then those of the
    /// views `shown`.
    fn write_strips(
        &mut self,
        device: &mut Device,
        shown: [Option<&WorldView>; MAX_WORLD_VIEWS],
    ) -> Result<(), RenderError> {
        self.main.first_vertex = 0;
        let ui = self.main.vertices();
        let mut count = ui + self.ui.strip_packed.len() / STRIP_VERTEX_FLOATS;
        for pass in drawn_passes(&mut self.views, shown) {
            pass.first_vertex = count;
            count += pass.vertices();
        }
        if count > self.strip_capacity {
            let capacity = count.next_power_of_two().max(self.strip_capacity * 2);
            let vertices = strip_buffer(device, capacity)?;
            device.destroy(self.strip_vertices);
            self.strip_vertices = vertices;
            self.strip_capacity = capacity;
        }
        let write = |device: &mut Device, first: usize, vertices: &[f32]| {
            if vertices.is_empty() {
                return Ok(());
            }
            device.write_buffer(self.strip_vertices, first * STRIP_VERTEX_FLOATS, vertices)
        };
        write(device, 0, &self.main.strips.packed)?;
        write(device, ui, &self.ui.strip_packed)?;
        for pass in drawn_passes(&mut self.views, shown) {
            write(device, pass.first_vertex, &pass.strips.packed)?;
        }
        Ok(())
    }

    /// Draws `pass` into `target`, cleared to `clear`: its steps in order.
    /// The particles' instances start at `particles`.
    fn draw_world(
        &self,
        device: &mut Device,
        world: &WorldPass,
        particles: usize,
        target: RenderTargetId,
        clear: LinearColor,
    ) -> Result<WorldDrawn, RenderError> {
        let mut drawn = WorldDrawn::default();
        // Every instance, and every strips' vertex, of a frame is numbered
        // by a u32.
        let first = world.first_instance as u32;
        let particles = particles as u32;
        let first_vertex = world.first_vertex as u32;
        let mut pass = device.begin_pass(target.into(), Some(clear))?;
        pass.set_uniforms(0, &world.uniform)?;
        let mut bound = Bound::Nothing;
        for &step in &world.steps {
            match step {
                Step::Sprites {
                    texture: (texture, pipe),
                    start,
                    count,
                } => {
                    // A tile layer between two batches, or in one, leaves
                    // its own program and buffers bound. The sprite and
                    // text programs share the instances.
                    if bound != Bound::Pipe(pipe) {
                        pass.set_pipeline(self.pipeline_of(pipe))?;
                        pass.set_vertex_buffer(0, self.instances, 0)?;
                        pass.set_vertex_buffer(1, self.quad, 0)?;
                        bound = Bound::Pipe(pipe);
                    }
                    pass.set_texture(0, texture, Sampler::NearestClamp)?;
                    let start = first + start;
                    pass.draw(0..4, start..start + count)?;
                    drawn.batches += 1;
                }
                Step::Particles(index) => {
                    let run = world.ready_runs[index as usize];
                    let pipe = Pipe::Sprite(run.blend);
                    if bound != Bound::Pipe(pipe) {
                        pass.set_pipeline(self.pipeline_of(pipe))?;
                        pass.set_vertex_buffer(0, self.instances, 0)?;
                        pass.set_vertex_buffer(1, self.quad, 0)?;
                        bound = Bound::Pipe(pipe);
                    }
                    pass.set_texture(0, run.texture, Sampler::NearestClamp)?;
                    let start = particles + run.start;
                    pass.draw(0..4, start..start + run.count)?;
                    drawn.batches += 1;
                    drawn.particles += run.count;
                }
                Step::Strips(index) => {
                    let run = world.strip_runs[index as usize];
                    let pipe = Pipe::Strip(run.blend);
                    if bound != Bound::Pipe(pipe) {
                        pass.set_pipeline(self.pipeline_of(pipe))?;
                        pass.set_vertex_buffer(0, self.strip_vertices, 0)?;
                        bound = Bound::Pipe(pipe);
                    }
                    pass.set_texture(0, run.texture, Sampler::NearestClamp)?;
                    let start = first_vertex + run.start;
                    pass.draw(start..start + run.count, 0..1)?;
                    drawn.batches += 1;
                    drawn.strips += run.strips;
                }
                Step::Tiles(index) => {
                    let layer = world.ready[index as usize];
                    if bound != Bound::Tiles {
                        pass.set_pipeline(self.tile_chunk)?;
                        pass.set_vertex_buffer(1, self.quad, 0)?;
                        bound = Bound::Tiles;
                    }
                    pass.set_uniforms(1, &layer.uniform)?;
                    pass.set_texture(0, layer.texture, Sampler::NearestClamp)?;
                    for chunk in &world.chunk_draws[layer.first as usize..layer.end as usize] {
                        pass.set_vertex_buffer(0, chunk.buffer, 0)?;
                        pass.draw(0..4, 0..chunk.count)?;
                        drawn.tiles += chunk.count;
                        drawn.chunks += 1;
                    }
                }
            }
        }
        Ok(drawn)
    }

    /// Writes again the instances of each run of particles whose texture
    /// failed, with the uv of all of its placeholder, over those written
    /// from `frame` from `particles` on. The main camera draws every layer,
    /// so its runs are all of them, for the views too.
    fn write_placeholder_runs(
        &mut self,
        device: &mut Device,
        frame: &RenderFrame,
        particles: usize,
    ) -> Result<(), RenderError> {
        const UV: usize = 6;
        let instances = frame.particles.instances();
        for run in self.main.ready_runs.iter().filter(|run| run.placeholder) {
            let start = run.start as usize * SPRITE_INSTANCE_FLOATS;
            let end = start + run.count as usize * SPRITE_INSTANCE_FLOATS;
            let Some(packed) = instances.get(start..end) else {
                continue;
            };
            self.placeholder_instances.clear();
            self.placeholder_instances.extend_from_slice(packed);
            let (quads, _) = self
                .placeholder_instances
                .as_chunks_mut::<SPRITE_INSTANCE_FLOATS>();
            for instance in quads {
                instance[UV..UV + 4].copy_from_slice(&[0.0, 0.0, 1.0, 1.0]);
            }
            let offset = (particles + run.start as usize) * SPRITE_INSTANCE_FLOATS;
            device.write_buffer(self.instances, offset, &self.placeholder_instances)?;
        }
        Ok(())
    }

    /// The pipeline that draws batches of `pipe`: its program's, in its
    /// blend mode.
    fn pipeline_of(&self, pipe: Pipe) -> PipelineId {
        match pipe {
            Pipe::Sprite(blend) => self.sprite.get(blend),
            Pipe::Text(blend) => self.text.get(blend),
            Pipe::Strip(blend) => self.strip.get(blend),
        }
    }

    /// Where the virtual image lands in an output of `size`.
    pub fn upscale(&self, size: UVec2) -> Upscale {
        Upscale::new(self.virtual_size, size)
    }

    /// Where the UI at `scale` lands in an output of `size`, as it is drawn
    /// there: [`UiSpace::new`] with the renderer's virtual resolution. Its
    /// [`UiSpace::to_ui`] gives the UI point under the pointer.
    pub fn ui_space(&self, scale: UiScale, size: UVec2) -> UiSpace {
        UiSpace::new(scale, self.virtual_size, size)
    }

    /// The world point under `screen`, in pixels from the top left of an
    /// output of `size`, as `camera` shows it: for aiming with the mouse.
    pub fn screen_to_world(&self, camera: &Camera2D, size: UVec2, screen: Vec2) -> Vec2 {
        let view = View::new(camera, self.virtual_size);
        view.unproject(view::screen_to_virtual(&self.upscale(size), screen))
    }

    /// Where `world` is in an output of `size`, in pixels from its top
    /// left, as `camera` shows it.
    pub fn world_to_screen(&self, camera: &Camera2D, size: UVec2, world: Vec2) -> Vec2 {
        WorldToScreen::new(camera, self.virtual_size, size).point(world)
    }
}

impl WorldPass {
    fn new() -> Self {
        Self {
            batcher: SpriteBatcher::new(),
            strips: StripPass::new(),
            strip_runs: Vec::new(),
            ready: Vec::new(),
            chunk_draws: Vec::new(),
            ready_runs: Vec::new(),
            inserts: Vec::new(),
            positions: Vec::new(),
            steps: Vec::new(),
            uniform: [0.0; 4],
            skipped: 0,
            first_instance: 0,
            first_vertex: 0,
        }
    }

    /// The sprites and glyphs packed.
    fn instances(&self) -> usize {
        self.batcher.instances().len() / SPRITE_INSTANCE_FLOATS
    }

    /// The strips' vertices packed.
    fn vertices(&self) -> usize {
        self.strips.packed.len() / STRIP_VERTEX_FLOATS
    }

    /// Plans and packs `world` as `shot` takes it, before any pass, which
    /// would borrow the device. It lays out its texts with `texts`, which
    /// keeps their counts until it lays out others; culls the frame's tile
    /// layers, uploading to `cache` the chunks it lacks; finds the textures
    /// of its runs of particles; and orders the draws, with each layer that
    /// draws a chunk, each run whose texture is ready, and the strips among
    /// the sprites. Strips with nothing between them, of one texture and
    /// blend mode, are one run.
    fn plan(
        &mut self,
        device: &mut Device,
        cache: &mut TileCache,
        texts: &mut TextPass<TextureId>,
        world: World<'_>,
        shot: Shot<'_>,
        texture: impl Fn(nadir_assets::Handle<Texture>) -> Option<(TextureId, bool)>,
    ) -> Result<(), RenderError> {
        let World {
            assets,
            tiles,
            frame,
        } = world;
        let shown = Shown {
            rect: shot.camera.cull_rect(shot.size),
            layers: shot.layers,
        };
        let culled = shot.culled.then_some(shown);
        let view = View::new(shot.camera, shot.size);
        self.uniform = view.uniform();
        texts.build_culled(&frame.texts, &Server(assets), shown);
        self.batcher.build_with(
            &frame.sprites,
            &texts.quads,
            shot.camera,
            culled,
            |sprite| texture(sprite.texture),
        );
        self.strips
            .build(&frame.strips, view.zoom(), culled, &texture);
        self.skipped = (self.batcher.stats().skipped)
            .saturating_add(texts.skipped_glyphs)
            .saturating_add(self.strips.skipped);

        self.ready.clear();
        self.chunk_draws.clear();
        let clock = chunks::clock_ms(frame.time);
        let seen = view.world_rect();
        // A frame of more than u32::MAX tile layers is far past any
        // budget; such layers are not drawn.
        for (submission, draw) in (0..u32::MAX).zip(&frame.tile_layers) {
            if !shot.layers.contains(draw.layer) {
                continue;
            }
            let Some(layer) = tiles.get(draw.tiles) else {
                continue;
            };
            let Some((texture, placeholder)) = texture(layer.tileset().texture) else {
                continue;
            };
            let Some(range) = chunks::visible_chunks(layer, seen) else {
                continue;
            };
            // Fewer draws than chunks in all the layers, so they fit.
            let first = self.chunk_draws.len() as u32;
            cache.prepare(device, draw.tiles, layer, range, &mut self.chunk_draws)?;
            let end = self.chunk_draws.len() as u32;
            if end > first {
                self.ready.push(ReadyLayer {
                    layer: draw.layer,
                    depth: draw.depth,
                    submission,
                    texture,
                    uniform: chunks::layer_uniform(layer, view.zoom(), placeholder, clock),
                    first,
                    end,
                });
            }
        }
        self.ready
            .sort_unstable_by_key(|layer| (layer.layer, layer.depth, layer.submission));

        self.ready_runs.clear();
        for run in frame.particles.runs() {
            if !shot.layers.contains(run.layer) {
                continue;
            }
            let Some((texture, placeholder)) = texture(run.texture) else {
                self.skipped = self.skipped.saturating_add(run.count);
                continue;
            };
            let depth = match run.sort {
                SortMode::YSort => sortable_bits(run.y),
                SortMode::Fixed(depth) => depth,
            };
            self.ready_runs.push(ReadyRun {
                layer: run.layer,
                depth,
                texture,
                placeholder,
                blend: run.blend,
                start: run.start,
                count: run.count,
            });
        }

        // The layers, then the runs, then the strips, each in their order,
        // at each layer and depth: so the positions never go down, as a
        // layer's goes before the sprites of its layer and depth and a
        // run's and a strip's after.
        self.inserts.clear();
        for (order, layer) in (0..).zip(&self.ready) {
            self.inserts.push(Insert {
                layer: layer.layer,
                depth: layer.depth,
                kind: InsertKind::Tiles,
                order,
            });
        }
        for (order, run) in (0..).zip(&self.ready_runs) {
            self.inserts.push(Insert {
                layer: run.layer,
                depth: run.depth,
                kind: InsertKind::Particles,
                order,
            });
        }
        // The strips are planned in draw order, which the sort keeps.
        for (order, strip) in (0..).zip(&self.strips.ready) {
            self.inserts.push(Insert {
                layer: strip.layer,
                depth: strip.depth,
                kind: InsertKind::Strip,
                order,
            });
        }
        self.inserts
            .sort_unstable_by_key(|insert| (insert.layer, insert.depth, insert.kind, insert.order));
        self.positions.clear();
        self.strip_runs.clear();
        for insert in &self.inserts {
            let position = match insert.kind {
                InsertKind::Tiles => self.batcher.position(insert.layer, insert.depth),
                InsertKind::Particles | InsertKind::Strip => {
                    self.batcher.position_after(insert.layer, insert.depth)
                }
            };
            let step = match insert.kind {
                InsertKind::Tiles => Step::Tiles(insert.order),
                InsertKind::Particles => Step::Particles(insert.order),
                InsertKind::Strip => {
                    let strip = self.strips.ready[insert.order as usize];
                    // A strip right after a run it can join, with no sprite
                    // between them, joins it: its vertices follow the run's.
                    if let Some(&(at, Step::Strips(run))) = self.positions.last() {
                        let run = &mut self.strip_runs[run as usize];
                        if at == position
                            && run.texture == strip.texture
                            && run.blend == strip.blend
                            && run.start + run.count == strip.start
                        {
                            run.count += strip.count;
                            run.strips += 1;
                            continue;
                        }
                    }
                    // Fewer runs than strips, which number fewer than
                    // u32::MAX.
                    let index = self.strip_runs.len() as u32;
                    self.strip_runs.push(StripRun {
                        texture: strip.texture,
                        blend: strip.blend,
                        start: strip.start,
                        count: strip.count,
                        strips: 1,
                    });
                    Step::Strips(index)
                }
            };
            self.positions.push((position, step));
        }
        chunks::steps(self.batcher.batches(), &self.positions, &mut self.steps);
        Ok(())
    }
}

/// The passes of the views `shown`, in the slots' order.
fn drawn_passes<'a>(
    views: &'a mut [WorldPass; MAX_WORLD_VIEWS],
    shown: [Option<&WorldView>; MAX_WORLD_VIEWS],
) -> impl Iterator<Item = &'a mut WorldPass> + use<'a> {
    let shown = shown.map(|view| view.is_some());
    views
        .iter_mut()
        .zip(shown)
        .filter_map(|(pass, shown)| shown.then_some(pass))
}

/// Makes the pipelines of the program `interface` from `source`, one in
/// each [`SpriteBlend`]: the multiply one from the sources with
/// [`MULTIPLY_DEFINE`] after their first line. If one fails, those made
/// before it are destroyed.
fn pipelines(
    device: &mut Device,
    interface: &Interface,
    source: ShaderSource<'_>,
) -> Result<Modes, RenderError> {
    let alpha = pipeline(device, interface, BlendMode::Alpha, source)?;
    let additive = match pipeline(device, interface, BlendMode::Additive, source) {
        Ok(additive) => additive,
        Err(error) => {
            device.destroy(alpha);
            return Err(error);
        }
    };
    let vertex = with_multiply(source.glsl_vs);
    let fragment = with_multiply(source.glsl_fs);
    let source = ShaderSource {
        glsl_vs: &vertex,
        glsl_fs: &fragment,
        msl: source.msl,
    };
    match pipeline(device, interface, BlendMode::Multiply, source) {
        Ok(multiply) => Ok(Modes([alpha, additive, multiply])),
        Err(error) => {
            device.destroy(alpha);
            device.destroy(additive);
            Err(error)
        }
    }
}

/// Makes the pipeline of the images of world views from the sprite
/// program's `source`: an image's colors are multiplied by their alpha
/// already, so they are added to what is under it, less its alpha.
fn view_image_pipeline(
    device: &mut Device,
    source: ShaderSource<'_>,
) -> Result<PipelineId, RenderError> {
    pipeline(device, &SPRITE, BlendMode::PremultipliedAlpha, source)
}

/// `source` with [`MULTIPLY_DEFINE`] after its first line, which a GLSL
/// source's `#version` must be; at its end, if it has no other.
fn with_multiply(source: &str) -> String {
    let split = source.find('\n').map_or(source.len(), |end| end + 1);
    let (first, rest) = source.split_at(split);
    let newline = if first.ends_with('\n') { "" } else { "\n" };
    let mut out = String::with_capacity(source.len() + MULTIPLY_DEFINE.len() + 1);
    out.push_str(first);
    out.push_str(newline);
    out.push_str(MULTIPLY_DEFINE);
    out.push_str(rest);
    out
}

/// Makes the pipeline of the program `interface` from `source`, blending
/// with `blend`: its instances, if it has any, in vertex buffer slot 0, and
/// its vertices in the next.
fn pipeline(
    device: &mut Device,
    interface: &Interface,
    blend: BlendMode,
    source: ShaderSource<'_>,
) -> Result<PipelineId, RenderError> {
    let (instance, instance_stride) = packed::<ATTRIBUTES>(interface.instance);
    let (vertex, vertex_stride) = packed::<ATTRIBUTES>(interface.vertex_attributes);
    let layouts = [
        VertexLayout {
            stride: instance_stride,
            step: VertexStep::Instance,
            attributes: &instance[..interface.instance.len()],
        },
        VertexLayout {
            stride: vertex_stride,
            step: VertexStep::Vertex,
            attributes: &vertex[..interface.vertex_attributes.len()],
        },
    ];
    let vertex_layouts = if interface.instance.is_empty() {
        &layouts[1..]
    } else {
        &layouts[..]
    };
    const {
        assert!(
            SPRITE.instance.len() <= ATTRIBUTES
                && SPRITE.vertex_attributes.len() <= ATTRIBUTES
                && TILE_CHUNK.instance.len() <= ATTRIBUTES
                && TILE_CHUNK.vertex_attributes.len() <= ATTRIBUTES
                && BLIT.instance.len() <= ATTRIBUTES
                && BLIT.vertex_attributes.len() <= ATTRIBUTES
                && TEXT.instance.len() <= ATTRIBUTES
                && TEXT.vertex_attributes.len() <= ATTRIBUTES
                && STRIP.instance.len() <= ATTRIBUTES
                && STRIP.vertex_attributes.len() <= ATTRIBUTES,
            "a program has more attributes than a slot has room for"
        );
    }
    Ok(device.create_pipeline(&PipelineDesc {
        label: interface.name,
        shader: source,
        vertex_layouts,
        uniform_blocks: interface.uniform_blocks,
        textures: interface.textures,
        blend,
        topology: Topology::TriangleStrip,
        target_format: TextureFormat::Rgba8Srgb,
    })?)
}

/// A buffer of `capacity` strips' vertices.
fn strip_buffer(device: &mut Device, capacity: usize) -> Result<BufferId, RenderError> {
    Ok(device.create_buffer(&BufferDesc {
        label: "strip vertices",
        kind: BufferKind::Vertex,
        usage: BufferUsage::Dynamic,
        size: capacity * STRIP_VERTEX_FLOATS * size_of::<f32>(),
    })?)
}

fn instance_buffer(device: &mut Device, capacity: usize) -> Result<BufferId, RenderError> {
    Ok(device.create_buffer(&BufferDesc {
        label: "sprite and glyph instances",
        kind: BufferKind::Vertex,
        usage: BufferUsage::Dynamic,
        size: capacity * SPRITE_INSTANCE_FLOATS * size_of::<f32>(),
    })?)
}

/// Reloads on a GPU: what is destroyed, and what is kept.
#[cfg(all(test, feature = "headless-test"))]
mod gpu_tests {
    use nadir_assets::OnFailure;
    use nadir_core::Rect;
    use nadir_gfx::{GfxError, ResourceKind};

    use super::*;
    use crate::ViewImage;
    use crate::gpu_test::device;

    /// How many pipelines a renderer makes: the sprite's, the text's and
    /// the strip's three, one in each blend mode, the sprite's for the
    /// images of world views, and the tile chunks' and the blit's one.
    const PIPELINES: usize = 12;

    /// The renderer's pipelines, by program in the order of
    /// `Program::ALL`: the sprite's, the text's and the strip's one in each
    /// blend mode, and the sprite's for the images of world views.
    fn programs(renderer: &Renderer) -> [Vec<PipelineId>; 5] {
        [
            [&renderer.sprite.0[..], &[renderer.view_image]].concat(),
            vec![renderer.tile_chunk],
            vec![renderer.blit],
            renderer.text.0.to_vec(),
            renderer.strip.0.to_vec(),
        ]
    }

    /// Whether `pipeline` can still be bound on `device`.
    fn alive(device: &mut Device, target: RenderTargetId, pipeline: PipelineId) -> bool {
        device.begin_offscreen_frame().expect("a frame");
        let set = device
            .begin_pass(target.into(), None)
            .expect("a pass")
            .set_pipeline(pipeline);
        device.end_offscreen_frame().expect("the end of the frame");
        match set {
            Ok(()) => true,
            Err(GfxError::StaleHandle(ResourceKind::Pipeline)) => false,
            Err(error) => panic!("{error}"),
        }
    }

    #[test]
    fn a_reload_destroys_the_program_it_replaces_and_a_refused_one_keeps_it() {
        let Some(mut device) = device() else { return };
        let size = UVec2::new(4, 4);
        let mut renderer = Renderer::new(
            &mut device,
            &RenderConfig {
                virtual_resolution: size,
            },
        )
        .expect("a renderer");
        let target = device
            .create_render_target(size, TextureFormat::Rgba8Srgb)
            .expect("a target");
        assert_eq!(Program::ALL.len(), 5);
        assert_eq!(device.live_pipelines(), PIPELINES);
        for (index, &program) in Program::ALL.iter().enumerate() {
            let before = programs(&renderer);
            let source = program.interface().source();
            renderer
                .reload_program(&mut device, program, source)
                .expect("the program rebuilt");
            let after = programs(&renderer);
            for (slot, (old, new)) in before.iter().zip(&after).enumerate() {
                if slot == index {
                    for (old, new) in old.iter().zip(new) {
                        assert_ne!(old, new, "{}", program.name());
                        assert!(
                            !alive(&mut device, target, *old),
                            "{}: an old one",
                            program.name()
                        );
                    }
                } else {
                    assert_eq!(old, new, "{}: another program", program.name());
                }
                for &new in new {
                    assert!(alive(&mut device, target, new));
                }
            }
            assert_eq!(device.live_pipelines(), PIPELINES, "{}", program.name());

            let broken = ShaderSource {
                glsl_fs: "#version 330 core\nout vec4 out_color;\nvoid main() { oops }",
                ..source
            };
            assert!(matches!(
                renderer.reload_program(&mut device, program, broken),
                Err(RenderError::Gfx(GfxError::Shader { .. }))
            ));
            assert_eq!(programs(&renderer), after, "{}: refused", program.name());
            for &kept in &after[index] {
                assert!(alive(&mut device, target, kept));
            }
            assert_eq!(
                device.live_pipelines(),
                PIPELINES,
                "{}: refused",
                program.name()
            );
        }
    }

    /// Draws an empty world into `output`, with a view of a square of the
    /// side `sizes` gives each slot, 0 for none, that the UI shows.
    fn draw_views(renderer: &mut Renderer, device: &mut Device, output: Output, sizes: [u32; 4]) {
        let mut frame = RenderFrame::new();
        for (slot, side) in ViewSlot::ALL.into_iter().zip(sizes) {
            if side > 0 {
                let view = WorldView::new(Camera2D::default(), UVec2::splat(side));
                frame.views.set(slot, view);
                let area = Rect::new(Vec2::ZERO, Vec2::ONE);
                frame.ui.view_image(ViewImage::new(slot, area));
            }
        }
        let assets = AssetServer::new("", OnFailure::Nothing);
        device.begin_offscreen_frame().expect("a frame");
        let drawn = renderer.render(device, &assets, &TileLayers::new(), &frame, output);
        device.end_offscreen_frame().expect("the end of the frame");
        let shown = sizes.iter().filter(|&&side| side > 0).count();
        assert_eq!(drawn.expect("a rendered frame").views as usize, shown);
    }

    #[test]
    fn views_share_the_targets_held_and_those_not_used_are_destroyed() {
        let Some(mut device) = device() else { return };
        let size = UVec2::new(8, 8);
        let mut renderer = Renderer::new(
            &mut device,
            &RenderConfig {
                virtual_resolution: size,
            },
        )
        .expect("a renderer");
        let target = device
            .create_render_target(size, TextureFormat::Rgba8Srgb)
            .expect("a target");
        let output = Output {
            target: target.into(),
            size,
        };
        draw_views(&mut renderer, &mut device, output, [16, 32, 0, 0]);
        let first = renderer.targets.held();
        assert_eq!(first.len(), 2);
        // A steady frame, and one where another view is of a size held,
        // make none.
        for sizes in [[16, 32, 0, 0], [0, 0, 32, 16], [32, 0, 16, 0]] {
            draw_views(&mut renderer, &mut device, output, sizes);
            let mut held = renderer.targets.held();
            assert_eq!(held.len(), 2, "{sizes:?}");
            held.retain(|target| !first.contains(target));
            assert_eq!(held, [], "{sizes:?}: none made");
        }
        // Four of one size have one each, one of them held already.
        draw_views(&mut renderer, &mut device, output, [16; 4]);
        let four = renderer.targets.held();
        assert_eq!(four.len(), MAX_WORLD_VIEWS);
        let kept = first.iter().filter(|target| four.contains(target)).count();
        assert_eq!(kept, 1);
        // With no views, none is held, and all of them are destroyed.
        draw_views(&mut renderer, &mut device, output, [0; 4]);
        assert_eq!(renderer.targets.held(), []);
        for gone in first.into_iter().chain(four) {
            assert_eq!(
                device.read_pixels(gone),
                Err(GfxError::StaleHandle(ResourceKind::RenderTarget))
            );
        }
    }

    #[test]
    fn a_reload_whose_multiply_pipeline_fails_keeps_every_pipeline() {
        let Some(mut device) = device() else { return };
        let size = UVec2::new(4, 4);
        let mut renderer = Renderer::new(
            &mut device,
            &RenderConfig {
                virtual_resolution: size,
            },
        )
        .expect("a renderer");
        let target = device
            .create_render_target(size, TextureFormat::Rgba8Srgb)
            .expect("a target");
        assert_eq!(device.live_pipelines(), PIPELINES);
        for program in [Program::Sprite, Program::Text, Program::Strip] {
            let before = programs(&renderer);
            let source = program.interface().source();
            // Only the multiply pipeline compiles this line.
            let branch = "#ifdef NADIR_MULTIPLY\n";
            let fragment = source
                .glsl_fs
                .replace(branch, "#ifdef NADIR_MULTIPLY\n    oops\n");
            assert_ne!(fragment, source.glsl_fs, "{}", program.name());
            let broken = ShaderSource {
                glsl_fs: &fragment,
                ..source
            };
            assert!(
                matches!(
                    renderer.reload_program(&mut device, program, broken),
                    Err(RenderError::Gfx(GfxError::Shader { .. }))
                ),
                "{}",
                program.name()
            );
            assert_eq!(programs(&renderer), before, "{}", program.name());
            for pipeline in before.iter().flatten() {
                assert!(alive(&mut device, target, *pipeline));
            }
            // The alpha and additive pipelines that built before the
            // multiply one failed were destroyed.
            assert_eq!(device.live_pipelines(), PIPELINES, "{}", program.name());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_multiply_define_goes_after_the_first_line() {
        let define = "#define NADIR_MULTIPLY\n";
        assert_eq!(
            with_multiply("#version 330 core\nvoid main() {}\n"),
            format!("#version 330 core\n{define}void main() {{}}\n")
        );
        // After a line that ends in CR LF too, and at the end of a source
        // of one line, or none.
        assert_eq!(
            with_multiply("#version 330 core\r\nvoid main() {}"),
            format!("#version 330 core\r\n{define}void main() {{}}")
        );
        assert_eq!(
            with_multiply("#version 330 core"),
            format!("#version 330 core\n{define}")
        );
        assert_eq!(with_multiply(""), format!("\n{define}"));
    }
}
