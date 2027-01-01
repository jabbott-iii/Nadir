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

//! F4's debug drawing (roadmap M7.12, ADR-0064; the nav grid and the paths
//! M9.5, ADR-0069; steering M14.6, ADR-0126): the overlays its window
//! ticks; and the game's overlays,
//! whose marks of [`DebugDraw`](crate::DebugDraw) are in the world or on
//! the screen (roadmap M13.7). Both draw their lines, outlines and fills as
//! render's strips of the debug UI's white texel, a pixel of the output
//! wide at any zoom, in the frame's UI over the virtual image, before the
//! debug UI's windows (roadmap M14.5, ADR-0125); their texts are drawn in
//! the world, or in the UI's pixels, as before.

use std::f32::consts::{PI, TAU};

use nadir_assets::Handle;
use nadir_collision::{ColliderKind, ConvexPolygon, PathResult, Shape};
use nadir_core::{Color, IVec2, Rect, UVec2, Vec2};
use nadir_debug::Ui;
use nadir_ecs::World;
use nadir_render::{
    Camera2D, Font, RenderFrame, SortMode, StripDraw, StripShape, TextDraw, Texture, TileLayer,
    TileLayers, UiList, UiScale, UiSpace, UiView, WorldToScreen,
};

use crate::debug_draw::{MarkKind, Overlay};
use crate::{
    Collider, Collisions, Dangers, DebugDraw, DebugSpace, EntityGroups, Hull, Navigation, Parent,
    PrevTransform, Steering, Transform, Velocity,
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
/// The velocity each [`Steering`] entity wants, as an arrow from its
/// center to where it would take it in its horizon.
pub(crate) const DESIRED: Color = Color::rgb(176, 176, 255);
/// The velocity steering chose for it, its [`Velocity`], the same way.
pub(crate) const STEERED: Color = Color::rgb(64, 255, 160);
/// The [`Dangers`]' circles.
pub(crate) const DANGER: Color = Color::rgb(255, 112, 64);
/// The spatial hash's cells and their counts.
pub(crate) const HASH: Color = Color::rgba(255, 255, 255, 160);
/// The tile layers' chunks.
pub(crate) const CHUNK: Color = Color::rgb(255, 160, 0);
/// The camera's cross and view.
pub(crate) const CAMERA: Color = Color::rgb(255, 64, 64);

/// How far each arm of the camera's cross reaches, in virtual pixels.
const CROSS: f32 = 6.0;

/// How wide each line is, in pixels of the output.
const LINE: f32 = 1.0;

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
    pub(crate) steering: bool,
    pub(crate) hash: bool,
    pub(crate) chunks: bool,
    pub(crate) camera: bool,
}

impl Overlays {
    /// The colliders, the triggers, the grid, the paths and steering: what
    /// a game's collision and its agents' ways are made of. The rest are
    /// the engine's insides.
    pub(crate) fn new() -> Self {
        Self {
            colliders: true,
            triggers: true,
            grid: true,
            nav_grid: false,
            paths: true,
            steering: true,
            hash: false,
            chunks: false,
            camera: false,
        }
    }

    /// Fills the window: a checkbox for each overlay, its name in its color,
    /// then one for each of `game`'s, the game's, named in the text's color.
    pub(crate) fn show(&mut self, ui: &mut Ui<'_>, game: &mut [Overlay]) {
        let rows: [(&str, Color, &mut bool); 9] = [
            ("Colliders##colliders", SOLID, &mut self.colliders),
            ("Triggers##triggers", TRIGGER, &mut self.triggers),
            ("Tile grid##grid", Color::rgb(0, 220, 255), &mut self.grid),
            (
                "Nav grid##nav_grid",
                Color::rgb(160, 255, 96),
                &mut self.nav_grid,
            ),
            ("Paths##paths", PATH, &mut self.paths),
            ("Steering##steering", STEERED, &mut self.steering),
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
    /// `virtual_resolution`, scaled up into an output of `output` pixels.
    /// Only what touches the view is drawn: the lines into the frame's UI,
    /// the texts into its world. With `white`, the debug UI's white texel,
    /// and `font`, its font.
    pub(crate) fn draw(
        &self,
        world: &World,
        (white, font): (Handle<Texture>, Handle<Font>),
        (virtual_resolution, output): (UVec2, UVec2),
        alpha: f32,
    ) {
        let mut frame = world.resource_mut::<RenderFrame>();
        let RenderFrame {
            camera,
            texts,
            tile_layers,
            ui,
            ..
        } = &mut *frame;
        let (view, zoom) = view(camera, virtual_resolution);
        let before = ui.view();
        ui.set_view(lines_view(virtual_resolution, output));
        let mut pen = Pen {
            ui,
            white,
            map: Map::World(WorldToScreen::new(camera, virtual_resolution, output)),
            pixel: 1.0 / zoom,
        };
        // Nothing of a hidden group is drawn, as in the game.
        let groups = EntityGroups::new(world);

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
                if !transforms.contains(entity) || !groups.is_shown(entity) {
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
            for (entity, path) in world.resource::<Navigation>().paths() {
                let PathResult::Found(points) = path else {
                    continue;
                };
                if !groups.is_shown(entity) {
                    continue;
                }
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

        if self.steering {
            let transforms = world.read::<Transform>();
            let previous = world.read::<PrevTransform>();
            let parents = world.read::<Parent>();
            let colliders = world.read::<Collider>();
            let velocities = world.read::<Velocity>();
            for (entity, steering) in world.read::<Steering>().iter() {
                if !groups.is_shown(entity) {
                    continue;
                }
                let place = crate::glue::drawn(&transforms, &previous, &parents, entity, alpha);
                let Some(place) = place else {
                    continue;
                };
                // From where its center is drawn, to where each velocity
                // would take it in its horizon.
                let center = crate::steering::center(&place, colliders.get(entity));
                let velocity = velocities
                    .get(entity)
                    .map_or(Vec2::ZERO, |velocity| velocity.0);
                for (velocity, color) in [(steering.desired, DESIRED), (velocity, STEERED)] {
                    let to = center + velocity * steering.horizon;
                    if touches(Rect::new(center.min(to), center.max(to)), view) {
                        pen.arrow(center, to, color);
                    }
                }
            }
            for danger in world.resource::<Dangers>().as_slice() {
                let reach = Vec2::splat(danger.radius.abs());
                if touches(
                    Rect::new(danger.center - reach, danger.center + reach),
                    view,
                ) {
                    pen.circle(danger.center, danger.radius, DANGER);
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
        ui.set_view(before);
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

/// The view a [`Pen`] draws in: pixels of an output of `output` pixels,
/// a free scale of 1, cut to where the virtual image of
/// `virtual_resolution` lands in it, so that no line is drawn on the bars.
fn lines_view(virtual_resolution: UVec2, output: UVec2) -> UiView {
    let image = UiSpace::new(UiScale::Pixel(1), virtual_resolution, output).rect;
    UiView::new(UiScale::Free(1.0)).clipped(Rect::new(image.min.as_vec2(), image.max.as_vec2()))
}

/// Where a [`Pen`] puts its points on the output: from the world, through
/// the camera, or from the virtual image's pixels, as pixel UI puts them.
#[derive(Clone, Copy, Debug)]
enum Map {
    World(WorldToScreen),
    Screen(UiSpace),
}

impl Map {
    /// Where `at` is on the output, in pixels from its top left.
    fn point(&self, at: Vec2) -> Vec2 {
        match self {
            Self::World(map) => map.point(at),
            Self::Screen(space) => space.to_screen(at),
        }
    }

    /// The output's pixels a unit spans.
    fn scale(&self) -> f32 {
        match self {
            Self::World(map) => map.scale(),
            Self::Screen(space) => space.scale,
        }
    }
}

/// Draws lines, outlines and fills a pixel of the output wide into a
/// frame's UI, as strips of the white texel: it takes points in the world
/// or on the screen, and puts them on the output with its [`Map`]. The UI's
/// view is [`lines_view`]'s while it draws.
struct Pen<'a> {
    ui: &'a mut UiList,
    white: Handle<Texture>,
    map: Map,
    /// A virtual pixel, in the units the pen is given: world units over
    /// the zoom, or 1 on the screen.
    pixel: f32,
}

impl Pen<'_> {
    /// Adds `shape`, its points already on the output.
    fn shape(&mut self, shape: StripShape<'_>) {
        self.ui.shape(StripDraw::new(self.white), shape);
    }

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
                self.closed(
                    points.len(),
                    |index| center + points[index].rotate(place.rotation),
                    color,
                );
            }
        }
    }

    /// `point` on the nearest corner of a virtual pixel, as render's view
    /// puts a sprite that is not turned: an outline drawn from snapped
    /// corners lies on the pixels a sprite of its rect covers.
    fn snap(&self, point: Vec2) -> Vec2 {
        (point / self.pixel + Vec2::splat(0.5)).floor() * self.pixel
    }

    /// `rect`'s corners on whole virtual pixels, on the output, a pixel of
    /// it apart at least each way.
    fn on_output(&self, rect: Rect) -> Rect {
        let (min, max) = (rect.min.min(rect.max), rect.min.max(rect.max));
        let min = self.map.point(self.snap(min));
        let max = self.map.point(self.snap(max)).max(min + Vec2::splat(LINE));
        Rect::new(min, max)
    }

    /// `rect`, filled, its corners on whole virtual pixels.
    fn fill(&mut self, rect: Rect, color: Color) {
        let rect = self.on_output(rect);
        let size = rect.max - rect.min;
        // An outline at least half as wide as the rect fills it.
        let width = size.x.max(size.y);
        self.shape(StripShape::Rect { rect, width, color });
    }

    /// The edges of `rect`, inside it, its corners on whole virtual
    /// pixels: one strip round it, so a color that is not opaque stays
    /// even. A rect too thin for two edges is filled, a pixel of the output
    /// at least each way.
    fn outline(&mut self, rect: Rect, color: Color) {
        let rect = self.on_output(rect);
        self.shape(StripShape::Rect {
            rect,
            width: LINE,
            color,
        });
    }

    /// A square `size` virtual pixels each way from `center`.
    fn dot(&mut self, center: Vec2, size: f32, color: Color) {
        let reach = Vec2::splat(self.pixel * size);
        self.fill(Rect::new(center - reach, center + reach), color);
    }

    /// A line from `from` to `to`, its ends cut square there.
    fn line(&mut self, from: Vec2, to: Vec2, color: Color) {
        let (from, to) = (self.map.point(from), self.map.point(to));
        self.shape(StripShape::Line {
            from,
            to,
            width: LINE,
            color,
        });
    }

    /// The closed outline through the `count` points `corner` gives, at
    /// most [`ConvexPolygon::MAX_POINTS`]: one strip that starts and ends
    /// half way along the edge from the last to the first, so that every
    /// corner is joined.
    fn closed(&mut self, count: usize, corner: impl Fn(usize) -> Vec2, color: Color) {
        let mut points = [Vec2::ZERO; ConvexPolygon::MAX_POINTS + 2];
        let count = count.min(ConvexPolygon::MAX_POINTS);
        if count < 2 {
            return;
        }
        let middle = (corner(count - 1) + corner(0)) * 0.5;
        points[0] = self.map.point(middle);
        for index in 0..count {
            points[index + 1] = self.map.point(corner(index));
        }
        points[count + 1] = points[0];
        self.shape(StripShape::Polyline {
            points: &points[..count + 2],
            width: LINE,
            color,
        });
    }

    /// A circle's outline, a line wide.
    fn circle(&mut self, center: Vec2, radius: f32, color: Color) {
        let scale = self.map.scale();
        self.shape(StripShape::Circle {
            center: self.map.point(center),
            radius: radius.abs() * scale,
            width: LINE,
            color,
        });
    }

    /// The part of a circle from `start`, `sweep` radians clockwise, at most
    /// a turn either way. A radius below 0 draws it on the other side.
    fn arc(&mut self, center: Vec2, radius: f32, (start, sweep): (f32, f32), color: Color) {
        let start = if radius < 0.0 { start + PI } else { start };
        let scale = self.map.scale();
        self.shape(StripShape::Arc {
            center: self.map.point(center),
            radius: radius.abs() * scale,
            start,
            end: start + sweep.clamp(-TAU, TAU),
            width: LINE,
            color,
        });
    }

    /// A line from `from` to `to`, and a head at `to`: two lines joined at
    /// its tip, each as long as [`HEAD`] virtual pixels, or half the arrow
    /// if that is shorter, turned [`HEAD_ANGLE`] each way from the arrow,
    /// back from its tip.
    fn arrow(&mut self, from: Vec2, to: Vec2, color: Color) {
        let along = to - from;
        let length = along.length();
        if !(length > 0.0 && length.is_finite()) {
            return;
        }
        self.line(from, to, color);
        let back = -along / length * (HEAD * self.pixel).min(length / 2.0);
        let head = [
            self.map.point(to + back.rotate(HEAD_ANGLE)),
            self.map.point(to),
            self.map.point(to + back.rotate(-HEAD_ANGLE)),
        ];
        self.shape(StripShape::Polyline {
            points: &head,
            width: LINE,
            color,
        });
    }
}

/// Draws the marks of `draw`'s overlays that draw into `frame`, a virtual
/// image of `virtual_resolution` scaled up into an output of `output`
/// pixels: the lines into its UI, those in the world unless they miss the
/// view its camera gives; the texts in the world into its texts, and those
/// on the screen into its UI, in its default view. With `white`, the debug
/// UI's white texel, and `font`, its font. A mark with a number that is not
/// finite is left out.
pub(crate) fn marks(
    draw: &DebugDraw,
    frame: &mut RenderFrame,
    (white, font): (Handle<Texture>, Handle<Font>),
    (virtual_resolution, output): (UVec2, UVec2),
) {
    let RenderFrame {
        camera, texts, ui, ..
    } = frame;
    let (view, zoom) = view(camera, virtual_resolution);
    let world = Map::World(WorldToScreen::new(camera, virtual_resolution, output));
    let screen = Map::Screen(UiSpace::new(UiScale::Pixel(1), virtual_resolution, output));
    let text_draw = |at: Vec2, color: Color| {
        let mut draw = TextDraw::new(font, at);
        draw.color = color;
        draw.layer = u8::MAX;
        draw.sort = SortMode::Fixed(u32::MAX);
        draw.layout.markup = false;
        draw
    };
    let before = ui.view();
    // The lines first, all in one view, then the screen's texts in theirs.
    ui.set_view(lines_view(virtual_resolution, output));
    for (mark, text) in draw.marks() {
        let Some(bounds) = bounds(mark.kind) else {
            continue;
        };
        let (map, pixel) = match mark.space {
            DebugSpace::World => {
                // An arrow's head reaches past its line's box.
                let reach = Vec2::splat(HEAD / zoom);
                let grown = Rect::new(bounds.min - reach, bounds.max + reach);
                if !touches(grown, view) {
                    continue;
                }
                (world, 1.0 / zoom)
            }
            DebugSpace::Screen => (screen, 1.0),
        };
        match (mark.kind, mark.space) {
            (MarkKind::Text { at, .. }, DebugSpace::World) => {
                texts.push(text_draw(at, mark.color), text);
            }
            (MarkKind::Text { .. }, DebugSpace::Screen) => {}
            (kind, _) => {
                let mut pen = Pen {
                    ui: &mut *ui,
                    white,
                    map,
                    pixel,
                };
                pen.mark(kind, mark.color);
            }
        }
    }
    ui.set_view(UiView::default());
    for (mark, text) in draw.marks() {
        if let (MarkKind::Text { at, .. }, DebugSpace::Screen) = (mark.kind, mark.space)
            && bounds(mark.kind).is_some()
        {
            ui.text(text_draw(at, mark.color), text);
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

impl Pen<'_> {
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
