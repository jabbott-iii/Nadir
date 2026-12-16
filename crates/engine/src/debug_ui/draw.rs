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

//! F4's debug drawing (roadmap M7.6, ADR-0064; the nav grid and the paths
//! M9.5, ADR-0069): the overlays its window ticks, drawn into the world as
//! sprites of the debug UI's white texel, a virtual pixel wide, in front of
//! every sprite, as the inspector's outline is (render's `DebugDrawList` is
//! not built); and the game's overlays, whose marks of
//! [`DebugDraw`](crate::DebugDraw) are drawn the same way, in the world or
//! the UI (roadmap M14.7).

use std::f32::consts::TAU;

use nadir_assets::Handle;
use nadir_collision::{ColliderKind, PathResult, Shape};
use nadir_core::{Color, IVec2, Rect, UVec2, Vec2};
use nadir_debug::Ui;
use nadir_ecs::World;
use nadir_render::{
    Camera2D, Font, RenderFrame, SortMode, SpriteDraw, TextDraw, Texture, TileLayer, TileLayers,
    UiList, UiView,
};

use crate::debug_draw::{MarkKind, Overlay};
use crate::{
    Collider, Collisions, DebugDraw, DebugSpace, Hull, Navigation, Parent, PrevTransform, Transform,
};

/// The solid colliders' outlines.
pub(crate) const SOLID: Color = Color::rgb(0, 220, 255);
/// The triggers' outlines.
pub(crate) const TRIGGER: Color = Color::rgb(255, 96, 255);
/// The collision grid's solid cells, filled.
pub(crate) const GRID: Color = Color::rgba(0, 220, 255, 56);
/// The open cells that paths cross, of `Navigation`'s own grid or else the
/// collision grid: a dot in each.
pub(crate) const NAV: Color = Color::rgba(160, 255, 96, 176);
/// The paths of [`Navigation`]: their legs, and a mark at the end of each.
pub(crate) const PATH: Color = Color::rgb(255, 214, 0);
/// The spatial hash's cells and their counts.
pub(crate) const HASH: Color = Color::rgba(255, 255, 255, 160);
/// The tile layers' chunks.
pub(crate) const CHUNK: Color = Color::rgb(255, 160, 0);
/// The camera's cross and view.
pub(crate) const CAMERA: Color = Color::rgb(255, 64, 64);

/// How far each arm of the camera's cross reaches, in virtual pixels.
const CROSS: f32 = 6.0;

/// How many sides a circle is drawn with.
const SIDES: u32 = 24;

/// How long each line of an arrow's head is, in virtual pixels, at most:
/// half the arrow's length where that is shorter.
const HEAD: f32 = 4.0;

/// How far each line of an arrow's head turns from the arrow, back from its
/// tip, in radians.
const HEAD_ANGLE: f32 = 0.5;

/// Which overlays draw, as the window's checkboxes leave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Overlays {
    pub(crate) colliders: bool,
    pub(crate) triggers: bool,
    pub(crate) grid: bool,
    pub(crate) nav_grid: bool,
    pub(crate) paths: bool,
    pub(crate) hash: bool,
    pub(crate) chunks: bool,
    pub(crate) camera: bool,
}

impl Overlays {
    /// The colliders, the triggers, the grid and the paths: what a game's
    /// collision and its agents' ways are made of. The rest are the
    /// engine's insides.
    pub(crate) fn new() -> Self {
        Self {
            colliders: true,
            triggers: true,
            grid: true,
            nav_grid: false,
            paths: true,
            hash: false,
            chunks: false,
            camera: false,
        }
    }

    /// Fills the window: a checkbox for each overlay, its name in its color,
    /// then one for each of `game`'s, the game's, named in the text's color.
    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, game: &mut [Overlay]) {
        let rows: [(&str, Color, &mut bool); 8] = [
            ("Colliders##colliders", SOLID, &mut self.colliders),
            ("Triggers##triggers", TRIGGER, &mut self.triggers),
            ("Tile grid##grid", Color::rgb(0, 220, 255), &mut self.grid),
            (
                "Nav grid##nav_grid",
                Color::rgb(160, 255, 96),
                &mut self.nav_grid,
            ),
            ("Paths##paths", PATH, &mut self.paths),
            (
                "Spatial hash##hash",
                Color::rgb(255, 255, 255),
                &mut self.hash,
            ),
            ("Tile chunks##chunks", CHUNK, &mut self.chunks),
            ("Camera##camera", CAMERA, &mut self.camera),
        ];
        for (text, color, on) in rows {
            let (name, id) = text.split_once("##").unwrap_or((text, text));
            ui.horizontal(|ui| {
                ui.with_id(id, |ui| {
                    ui.checkbox("##on", on);
                });
                ui.label_colored(color, name);
            });
        }
        // The game's names are apart from the engine's IDs.
        ui.with_id("nadir::game", |ui| {
            for overlay in game {
                ui.horizontal(|ui| {
                    ui.with_id(overlay.name, |ui| {
                        ui.checkbox("##on", &mut overlay.ticked);
                    });
                    ui.label(overlay.name);
                });
            }
        });
    }

    /// Draws the overlays ticked into `world`'s frame, as it is drawn: each
    /// entity `alpha` of the way from the last tick's place to this one's,
    /// in the view the frame's camera gives a virtual image of
    /// `virtual_resolution`. Only what touches the view is drawn. With
    /// `white`, the debug UI's white texel, and `font`, its font.
    pub(crate) fn draw(
        &self,
        world: &World,
        white: Handle<Texture>,
        font: Handle<Font>,
        virtual_resolution: UVec2,
        alpha: f32,
    ) {
        let mut frame = world.resource_mut::<RenderFrame>();
        let RenderFrame {
            camera,
            sprites,
            texts,
            tile_layers,
            ..
        } = &mut *frame;
        let (view, zoom) = view(camera, virtual_resolution);
        let mut pen = Pen {
            sprites,
            white,
            width: 1.0 / zoom,
        };

        if self.colliders || self.triggers {
            let transforms = world.read::<Transform>();
            let previous = world.read::<PrevTransform>();
            let parents = world.read::<Parent>();
            let colliders = world.read::<Collider>();
            let hulls = world.read::<Hull>();
            // Each entity's `Collider`, then each one's `Hull`.
            let own = colliders
                .iter()
                .map(|(entity, collider)| (entity, std::slice::from_ref(collider)));
            let parts = hulls.iter().map(|(entity, hull)| (entity, hull.parts()));
            for (entity, colliders) in own.chain(parts) {
                if !transforms.contains(entity) {
                    continue;
                }
                // Where the frame draws the entity, and how far turned,
                // `alpha` of the way from the last tick's place, as
                // `nadir::extract_sprites` does: a child where its root is
                // drawn, by its offset, as its sprite would be, since its
                // own place is the root's at the tick.
                let place = crate::glue::drawn(&transforms, &previous, &parents, entity, alpha);
                let Some(place) = place else {
                    continue;
                };
                for collider in colliders {
                    let collider = collider.0;
                    let (on, color) = match collider.kind {
                        ColliderKind::Solid => (self.colliders, SOLID),
                        ColliderKind::Trigger => (self.triggers, TRIGGER),
                    };
                    if on {
                        pen.collider(collider, place, view, color);
                    }
                }
            }
        }

        if self.grid || self.hash {
            let collisions = world.resource::<Collisions>();
            if self.grid {
                let grid = collisions.grid();
                if grid.width() > 0 && grid.height() > 0 && grid.cell_size() > 0.0 {
                    let last = IVec2::new(
                        i32::try_from(grid.width() - 1).unwrap_or(i32::MAX),
                        i32::try_from(grid.height() - 1).unwrap_or(i32::MAX),
                    );
                    let first = grid.cell_at(view.min).max(IVec2::ZERO);
                    let end = grid.cell_at(view.max).min(last);
                    for y in first.y..=end.y {
                        for x in first.x..=end.x {
                            let cell = IVec2::new(x, y);
                            if grid.is_solid(cell) {
                                pen.fill(grid.cell_rect(cell), GRID);
                            }
                        }
                    }
                }
            }
            if self.hash {
                collisions.world().hash_cells(|cell, count| {
                    if !touches(cell, view) {
                        return;
                    }
                    pen.outline(cell, HASH);
                    let mut draw = TextDraw::new(font, cell.min + Vec2::splat(2.0 / zoom));
                    draw.color = HASH;
                    draw.layer = u8::MAX;
                    draw.sort = SortMode::Fixed(u32::MAX);
                    draw.layout.markup = false;
                    texts.write(draw, format_args!("{count}"));
                });
            }
        }

        if self.nav_grid {
            let collisions = world.resource::<Collisions>();
            let navigation = world.resource::<Navigation>();
            let grid = navigation.grid().unwrap_or(collisions.grid());
            if grid.width() > 0 && grid.height() > 0 {
                let last = IVec2::new(
                    i32::try_from(grid.width() - 1).unwrap_or(i32::MAX),
                    i32::try_from(grid.height() - 1).unwrap_or(i32::MAX),
                );
                let first = grid.cell_at(view.min).max(IVec2::ZERO);
                let end = grid.cell_at(view.max).min(last);
                for y in first.y..=end.y {
                    for x in first.x..=end.x {
                        let cell = IVec2::new(x, y);
                        if !grid.is_solid(cell) {
                            pen.dot(grid.cell_rect(cell).center(), 1.0, NAV);
                        }
                    }
                }
            }
        }

        if self.paths {
            for (_, path) in world.resource::<Navigation>().paths() {
                let PathResult::Found(points) = path else {
                    continue;
                };
                for leg in points.windows(2) {
                    let (from, to) = (leg[0], leg[1]);
                    if touches(Rect::new(from.min(to), from.max(to)), view) {
                        pen.line(from, to, PATH);
                    }
                }
                for &corner in points.iter().skip(1) {
                    if touches(Rect::new(corner, corner), view) {
                        pen.dot(corner, 1.5, PATH);
                    }
                }
            }
        }

        if self.chunks {
            let layers = world.resource::<TileLayers>();
            for drawn in tile_layers.iter() {
                let Some(layer) = layers.get(drawn.tiles) else {
                    continue;
                };
                chunks(layer, view, |rect| pen.outline(rect, CHUNK));
            }
        }

        if self.camera {
            let arm = CROSS / zoom;
            let at = camera.position;
            pen.line(at - Vec2::new(arm, 0.0), at + Vec2::new(arm, 0.0), CAMERA);
            pen.line(at - Vec2::new(0.0, arm), at + Vec2::new(0.0, arm), CAMERA);
            pen.outline(view, CAMERA);
        }
    }
}

/// The part of the world a camera shows in a virtual image of
/// `virtual_resolution`, and its zoom, as render's view makes them: the
/// zoom rounded to a whole number, at least 1, around the camera's
/// position and its shake.
pub(crate) fn view(camera: &Camera2D, virtual_resolution: UVec2) -> (Rect, f32) {
    let zoom = (camera.zoom + 0.5).floor().max(1.0);
    let zoom = if zoom.is_finite() { zoom } else { 1.0 };
    let half = virtual_resolution.max(UVec2::ONE).as_vec2() / (2.0 * zoom);
    let center = camera.position + camera.shake;
    (Rect::new(center - half, center + half), zoom)
}

/// Calls `each` with the rect of each chunk of `layer` that touches
/// `view`: [`TileLayer::CHUNK`] tiles a side, cut at the layer's edge.
pub(crate) fn chunks(layer: &TileLayer, view: Rect, mut each: impl FnMut(Rect)) {
    let tile = layer.tile_size();
    let side = TileLayer::CHUNK as f32 * tile;
    if !(side > 0.0 && side.is_finite()) {
        return;
    }
    let origin = layer.origin();
    let end = origin + layer.size().as_vec2() * tile;
    let count = layer.chunks();
    for y in 0..count.y {
        for x in 0..count.x {
            let min = origin + Vec2::new(x as f32, y as f32) * side;
            let rect = Rect::new(min, (min + Vec2::splat(side)).min(end));
            if touches(rect, view) {
                each(rect);
            }
        }
    }
}

/// Whether `a` and `b` touch or overlap, edges included: a box of no area
/// (a collider of no half width) is drawn too.
fn touches(a: Rect, b: Rect) -> bool {
    a.min.x <= b.max.x && a.max.x >= b.min.x && a.min.y <= b.max.y && a.max.y >= b.min.y
}

/// Where a [`Pen`]'s sprites go: the world's, or the UI's.
trait Sprites {
    fn push_sprite(&mut self, sprite: SpriteDraw);
}

impl Sprites for Vec<SpriteDraw> {
    fn push_sprite(&mut self, sprite: SpriteDraw) {
        self.push(sprite);
    }
}

impl Sprites for UiList {
    fn push_sprite(&mut self, sprite: SpriteDraw) {
        self.sprite(sprite);
    }
}

/// Draws lines a set width into a frame's sprites, or its UI's, of the
/// white texel, in front of every sprite of the top layer.
struct Pen<'a, S: Sprites> {
    sprites: &'a mut S,
    white: Handle<Texture>,
    /// In the units drawn in: world units, or the UI's.
    width: f32,
}

impl<S: Sprites> Pen<'_, S> {
    /// The outline of `collider` on an entity drawn at `place`, unless it
    /// is outside `view`. A polygon is turned about its center by the
    /// entity's rotation, as the collision world turns it, and a box is not
    /// turned (ADR-0115, ADR-0117).
    fn collider(
        &mut self,
        collider: nadir_collision::Collider,
        place: Transform,
        view: Rect,
        color: Color,
    ) {
        let at = place.position;
        if !touches(collider.bounds(at), view) {
            return;
        }
        let center = collider.center(at);
        match collider.shape {
            Shape::Aabb { half } => self.outline(Rect::new(center - half, center + half), color),
            Shape::Circle { radius } => self.circle(center, radius, color),
            Shape::Polygon(polygon) => {
                let points = polygon.points();
                let turned =
                    |index: usize| center + points[index % points.len()].rotate(place.rotation);
                for index in 0..points.len() {
                    self.line(turned(index), turned(index + 1), color);
                }
            }
        }
    }

    /// `point` on the nearest corner of a virtual pixel, as render's view
    /// puts a sprite that is not turned: an edge drawn from snapped corners
    /// meets the next exactly.
    fn snap(&self, point: Vec2) -> Vec2 {
        let zoom = 1.0 / self.width;
        (point * zoom + Vec2::splat(0.5)).floor() / zoom
    }

    /// A sprite over `rect`, its corners on whole virtual pixels.
    fn fill(&mut self, rect: Rect, color: Color) {
        let (min, max) = (self.snap(rect.min), self.snap(rect.max));
        self.sprite(min, max - min, color);
    }

    /// A sprite of `size` with its top-left corner at `at`.
    fn sprite(&mut self, at: Vec2, size: Vec2, color: Color) {
        let mut draw = SpriteDraw::new(self.white, at, size);
        draw.pivot = Vec2::ZERO;
        draw.color = color;
        draw.layer = u8::MAX;
        draw.sort = SortMode::Fixed(u32::MAX);
        self.sprites.push_sprite(draw);
    }

    /// The edges of `rect`, inside it, its corners on whole virtual
    /// pixels: four sprites that meet and do not overlap, so a color that
    /// is not opaque stays even. A rect too thin for two edges is filled,
    /// a pixel at least each way.
    fn outline(&mut self, rect: Rect, color: Color) {
        let (min, max) = (rect.min.min(rect.max), rect.min.max(rect.max));
        let (min, max) = (self.snap(min), self.snap(max));
        let w = self.width;
        if max.x - min.x < 2.0 * w || max.y - min.y < 2.0 * w {
            self.sprite(min, (max - min).max(Vec2::splat(w)), color);
            return;
        }
        self.sprite(min, Vec2::new(max.x - min.x, w), color);
        self.sprite(
            Vec2::new(min.x, max.y - w),
            Vec2::new(max.x - min.x, w),
            color,
        );
        let side = Vec2::new(w, max.y - min.y - 2.0 * w);
        self.sprite(Vec2::new(min.x, min.y + w), side, color);
        self.sprite(Vec2::new(max.x - w, min.y + w), side, color);
    }

    /// A square `size` lines wide each way from `center`.
    fn dot(&mut self, center: Vec2, size: f32, color: Color) {
        let reach = Vec2::splat(self.width * size);
        self.fill(Rect::new(center - reach, center + reach), color);
    }

    /// A line from `from` to `to`, centered on it: a sprite turned about
    /// its start.
    fn line(&mut self, from: Vec2, to: Vec2, color: Color) {
        let along = to - from;
        let length = along.length();
        if !(length > 0.0 && length.is_finite()) {
            return;
        }
        let mut draw = SpriteDraw::new(self.white, from, Vec2::new(length, self.width));
        draw.pivot = Vec2::new(0.0, 0.5);
        draw.rotation = along.y.atan2(along.x);
        draw.color = color;
        draw.layer = u8::MAX;
        draw.sort = SortMode::Fixed(u32::MAX);
        self.sprites.push_sprite(draw);
    }

    /// A circle of [`SIDES`] lines.
    fn circle(&mut self, center: Vec2, radius: f32, color: Color) {
        let point = |side: u32| {
            let angle = side as f32 / SIDES as f32 * TAU;
            center + Vec2::new(angle.cos(), angle.sin()) * radius
        };
        for side in 0..SIDES {
            self.line(point(side), point(side + 1), color);
        }
    }

    /// The part of a circle from `start`, `sweep` radians clockwise, at most
    /// a turn either way: as many lines as that part of [`SIDES`] needs, at
    /// least one.
    fn arc(&mut self, center: Vec2, radius: f32, (start, sweep): (f32, f32), color: Color) {
        let sweep = sweep.clamp(-TAU, TAU);
        // NaN is 0 sides here, and draws nothing below.
        let sides = ((sweep.abs() / TAU * SIDES as f32).ceil() as u32).max(1);
        let point = |side: u32| {
            let angle = start + sweep * side as f32 / sides as f32;
            center + Vec2::new(angle.cos(), angle.sin()) * radius
        };
        for side in 0..sides {
            self.line(point(side), point(side + 1), color);
        }
    }

    /// A line from `from` to `to`, and a head at `to`: two lines, each as
    /// long as [`HEAD`] widths of a line, or half the arrow if that is
    /// shorter, turned [`HEAD_ANGLE`] each way from the arrow, back from
    /// its tip.
    fn arrow(&mut self, from: Vec2, to: Vec2, color: Color) {
        let along = to - from;
        let length = along.length();
        if !(length > 0.0 && length.is_finite()) {
            return;
        }
        self.line(from, to, color);
        let back = -along / length * (HEAD * self.width).min(length / 2.0);
        self.line(to, to + back.rotate(HEAD_ANGLE), color);
        self.line(to, to + back.rotate(-HEAD_ANGLE), color);
    }
}

/// Draws the marks of `draw`'s overlays that draw into `frame`: those in
/// the world into its sprites and texts, unless they miss the view its
/// camera gives a virtual image of `virtual_resolution`, and those on the
/// screen into its UI, in its default view; with `white`, the debug UI's
/// white texel, and `font`, its font. A mark with a number that is not
/// finite is left out.
pub(crate) fn marks(
    draw: &DebugDraw,
    frame: &mut RenderFrame,
    (white, font): (Handle<Texture>, Handle<Font>),
    virtual_resolution: UVec2,
) {
    let RenderFrame {
        camera,
        sprites,
        texts,
        ui,
        ..
    } = frame;
    let (view, zoom) = view(camera, virtual_resolution);
    let mut world = Pen {
        sprites,
        white,
        width: 1.0 / zoom,
    };
    let before = ui.view();
    ui.set_view(UiView::default());
    for (mark, text) in draw.marks() {
        let Some(bounds) = bounds(mark.kind) else {
            continue;
        };
        let text_draw = |at: Vec2| {
            let mut draw = TextDraw::new(font, at);
            draw.color = mark.color;
            draw.layer = u8::MAX;
            draw.sort = SortMode::Fixed(u32::MAX);
            draw.layout.markup = false;
            draw
        };
        match mark.space {
            DebugSpace::World => {
                // An arrow's head reaches past its line's box.
                let reach = Vec2::splat(HEAD * world.width);
                let grown = Rect::new(bounds.min - reach, bounds.max + reach);
                if !touches(grown, view) {
                    continue;
                }
                if let MarkKind::Text { at, .. } = mark.kind {
                    texts.push(text_draw(at), text);
                } else {
                    world.mark(mark.kind, mark.color);
                }
            }
            DebugSpace::Screen => {
                if let MarkKind::Text { at, .. } = mark.kind {
                    ui.text(text_draw(at), text);
                } else {
                    let mut screen = Pen {
                        sprites: &mut *ui,
                        white,
                        width: 1.0,
                    };
                    screen.mark(mark.kind, mark.color);
                }
            }
        }
    }
    ui.set_view(before);
}

/// The box round a mark's points, or its text's corner, or `None` if one
/// of its numbers is not finite.
fn bounds(kind: MarkKind) -> Option<Rect> {
    let (rect, angles) = match kind {
        MarkKind::Line { from, to } | MarkKind::Arrow { from, to } => {
            (Rect::new(from.min(to), from.max(to)), Vec2::ZERO)
        }
        MarkKind::Circle { center, radius } => {
            let reach = Vec2::splat(radius.abs());
            (Rect::new(center - reach, center + reach), Vec2::ZERO)
        }
        MarkKind::Arc {
            center,
            radius,
            start,
            sweep,
        } => {
            let reach = Vec2::splat(radius.abs());
            let rect = Rect::new(center - reach, center + reach);
            (rect, Vec2::new(start, sweep))
        }
        MarkKind::Rect(rect) => (rect, Vec2::ZERO),
        MarkKind::Text { at, .. } => (Rect::new(at, at), Vec2::ZERO),
    };
    let numbers = [rect.min, rect.max, angles];
    numbers
        .iter()
        .all(|n| n.x.is_finite() && n.y.is_finite())
        .then_some(rect)
}

impl<S: Sprites> Pen<'_, S> {
    /// The lines of a mark that is not a text, in `color`.
    fn mark(&mut self, kind: MarkKind, color: Color) {
        match kind {
            MarkKind::Line { from, to } => self.line(from, to, color),
            MarkKind::Arrow { from, to } => self.arrow(from, to, color),
            MarkKind::Circle { center, radius } => self.circle(center, radius, color),
            MarkKind::Arc {
                center,
                radius,
                start,
                sweep,
            } => self.arc(center, radius, (start, sweep), color),
            MarkKind::Rect(rect) => self.outline(rect, color),
            MarkKind::Text { .. } => {}
        }
    }
}
