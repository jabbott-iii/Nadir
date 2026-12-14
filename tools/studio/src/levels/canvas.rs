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

//! The level editor's canvas: the level drawn layer by layer, the bottom
//! one first, and the pointer's strokes on it. The wheel zooms about the
//! pointer, through [`ZOOMS`]; the Pan tool drags the view.
//!
//! A press, the frames it is held, and its release are one stroke, which
//! [`Editor::follow_pointer`] takes a frame at a time: Paint and Erase run
//! along the cells the pointer crossed, Fill and Pick act on the press,
//! Select picks the entity pressed and drags it, and Place places one.

use nadir_codec::ldtk::{LayerInstance, TileInstance, TilesetDef};
use nadir_core::{Color, Rect, Vec2};
use nadir_debug::{Style, Ui};

use super::{Drag, Editable, Editor, Message, TileImage, Tool, edit};
use crate::theme;

/// The zooms the wheel steps through: UI units a pixel of the level.
pub(crate) const ZOOMS: [f32; 8] = [0.25, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0];
/// The least size of a cell on screen, in UI units, for the picked
/// layer's grid to be drawn.
const GRID_FROM: f32 = 8.0;
/// How opaque an IntGrid's cells and an entity's box are, of 255.
const WASH: f32 = 96.0;

/// How the canvas shows the level: its zoom, and where its top-left corner
/// is on the canvas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    /// UI units a pixel of the level: one of [`ZOOMS`].
    pub(crate) zoom: f32,
    /// Where the level's top-left corner is, from the canvas's, in UI
    /// units.
    pub(crate) offset: Vec2,
    /// Whether it was fitted to the canvas, as it is the first time the
    /// canvas is drawn.
    pub(crate) fitted: bool,
    /// The canvas's size when it was last drawn, in UI units.
    pub(crate) room: Vec2,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            offset: Vec2::ZERO,
            fitted: false,
            room: Vec2::ZERO,
        }
    }
}

impl Camera {
    /// Shows a level of `size` pixels in a canvas of `room` UI units: at
    /// the largest of [`ZOOMS`] it fits at, or the least, in the middle.
    pub(crate) fn fit(&mut self, size: Vec2, room: Vec2) {
        self.zoom = ZOOMS
            .iter()
            .rev()
            .copied()
            .find(|&zoom| size.x * zoom <= room.x && size.y * zoom <= room.y)
            .unwrap_or(ZOOMS[0]);
        let offset = ((room - size * self.zoom) * 0.5).floor();
        self.offset = if offset.x.is_finite() && offset.y.is_finite() {
            offset
        } else {
            Vec2::ZERO
        };
        self.fitted = true;
    }

    /// Steps `steps` of [`ZOOMS`] in, or out for fewer than 0, keeping the
    /// point of the level at `about`, from the canvas's top-left corner,
    /// where it is.
    pub(crate) fn zoom_by(&mut self, steps: i32, about: Vec2) {
        let last = ZOOMS.len() - 1;
        let now = ZOOMS
            .iter()
            .position(|&zoom| zoom >= self.zoom)
            .unwrap_or(last);
        let to = now.saturating_add_signed(steps as isize).min(last);
        let zoom = ZOOMS[to];
        if zoom != self.zoom {
            self.offset = (about - (about - self.offset) * (zoom / self.zoom)).round();
            self.zoom = zoom;
        }
    }

    /// The place in the level at `at`, a point of the screen, on a canvas
    /// at `canvas`.
    pub(crate) fn to_level(self, canvas: Rect, at: Vec2) -> Vec2 {
        (at - canvas.min - self.offset) / self.zoom
    }

    /// The point of the screen at `at`, a place in the level, on a canvas
    /// at `canvas`.
    pub(crate) fn to_screen(self, canvas: Rect, at: Vec2) -> Vec2 {
        canvas.min + self.offset + at * self.zoom
    }

    /// Where `rect`, in the level, is on the screen.
    fn rect_on(self, canvas: Rect, rect: Rect) -> Rect {
        Rect::new(
            self.to_screen(canvas, rect.min),
            self.to_screen(canvas, rect.max),
        )
    }
}

/// Draws `editor`'s level over the whole of `ui`'s bounds, and takes the
/// pointer's strokes and the wheel on it; whether the pointer is held on
/// it.
pub(crate) fn show(editor: &mut Editor, ui: &mut Ui<'_>, style: &Style) -> bool {
    let canvas = ui.bounds();
    if canvas.is_empty() {
        return false;
    }
    let size = Vec2::new(editor.level.width as f32, editor.level.height as f32);
    editor.camera.room = canvas.size();
    if !editor.camera.fitted {
        editor.camera.fit(size, canvas.size());
    }
    let response = ui.hit("##level canvas", canvas);
    let pointer = ui.pointer();
    let turn = ui.wheel(canvas);
    if turn != 0.0 {
        editor
            .camera
            .zoom_by(turn.signum() as i32, pointer - canvas.min);
    }
    let at = editor.camera.to_level(canvas, pointer);
    editor.hover = (response.hovered || response.active).then_some(at);
    editor.follow_pointer(response.active, at, pointer);
    draw(editor, ui, style, canvas);
    response.active
}

impl Editor {
    /// Takes the pointer this frame: `held` on the canvas, at `at` in the
    /// level and `screen` on the screen. A press is the first frame it is
    /// held; the release, the first after.
    pub(crate) fn follow_pointer(&mut self, held: bool, at: Vec2, screen: Vec2) {
        let pressed = held && !self.gesture.holding;
        if !held {
            if self.gesture.holding {
                self.end_stroke();
                self.gesture = super::Gesture::default();
            }
            return;
        }
        if pressed {
            self.gesture.holding = true;
            self.gesture.pointer = screen;
            self.press(at);
        } else {
            self.drag(at, screen);
        }
        self.gesture.pointer = screen;
    }

    /// What a press at `at` does, by the tool.
    fn press(&mut self, at: Vec2) {
        match self.tool {
            Tool::Paint | Tool::Erase => self.paint_to(at),
            Tool::Fill => self.fill(at),
            Tool::Pick => self.pick(at),
            Tool::Select => self.grab(at),
            Tool::Place => self.place(at),
            Tool::Pan => {}
        }
    }

    /// What the pointer, held, does at `at`, `screen` on the screen.
    fn drag(&mut self, at: Vec2, screen: Vec2) {
        match self.tool {
            Tool::Paint | Tool::Erase => self.paint_to(at),
            Tool::Select => self.move_to(at),
            Tool::Pan => {
                let moved = screen - self.gesture.pointer;
                self.camera.offset += moved;
            }
            Tool::Fill | Tool::Pick | Tool::Place => {}
        }
    }

    /// The tile set the layer of index `index` places its tiles from.
    pub(crate) fn tileset_of(&self, index: usize) -> Option<&TilesetDef> {
        let layer = self.layers().get(index)?;
        let uid = layer.tileset.or_else(|| {
            self.project()
                .layer(layer.layer_def)
                .and_then(|def| def.tileset)
        })?;
        self.project().tileset(uid)
    }

    /// Paints, or erases, the cells from the last one of the stroke to the
    /// one at `at`, as part of the stroke.
    fn paint_to(&mut self, at: Vec2) {
        let index = self.layer;
        let Some(layer) = self.layers().get(index) else {
            return;
        };
        let editable = Editable::of(layer);
        let Some(cell) = edit::cell_at(layer, at) else {
            return;
        };
        if self.gesture.cell == Some(cell) {
            return;
        }
        let erase = self.tool == Tool::Erase;
        let tileset = self.tileset_of(index).cloned();
        let (tile, value) = (self.tile, self.value);
        match editable {
            Editable::Tiles if !erase && (tile.is_none() || tileset.is_none()) => {
                self.message = Message::error("Pick a tile to paint first.");
                return;
            }
            Editable::Tiles | Editable::Cells => {}
            Editable::Entities | Editable::No(_) => return,
        }
        let mut cells = Vec::new();
        edit::line(self.gesture.cell.unwrap_or(cell), cell, &mut cells);
        self.gesture.cell = Some(cell);
        self.begin_stroke();
        let Some(layer) = self
            .level
            .layers
            .as_mut()
            .and_then(|layers| layers.get_mut(index))
        else {
            return;
        };
        for cell in cells {
            match (editable, erase, tile, &tileset) {
                (Editable::Tiles, true, ..) => {
                    edit::erase_tile(layer, cell);
                }
                (Editable::Tiles, false, Some(tile), Some(tileset)) => {
                    edit::paint_tile(layer, tileset, cell, tile);
                }
                (Editable::Cells, true, ..) => {
                    edit::set_cell(layer, cell, 0);
                }
                (Editable::Cells, false, ..) => {
                    edit::set_cell(layer, cell, value);
                }
                _ => {}
            }
        }
    }

    /// Fills the cells joined to the one at `at` that hold what it holds.
    fn fill(&mut self, at: Vec2) {
        let index = self.layer;
        let Some(layer) = self.layers().get(index) else {
            return;
        };
        let editable = Editable::of(layer);
        let Some(cell) = edit::cell_at(layer, at) else {
            return;
        };
        let tileset = self.tileset_of(index).cloned();
        let (tile, value) = (self.tile, self.value);
        if editable == Editable::Tiles && (tile.is_none() || tileset.is_none()) {
            self.message = Message::error("Pick a tile to fill with first.");
            return;
        }
        self.edit(|_, level| {
            let Some(layer) = level
                .layers
                .as_mut()
                .and_then(|layers| layers.get_mut(index))
            else {
                return false;
            };
            match (editable, &tileset) {
                (Editable::Tiles, Some(tileset)) => edit::fill_tiles(layer, tileset, cell, tile),
                (Editable::Cells, _) => edit::fill_cells(layer, cell, value),
                _ => false,
            }
        });
    }

    /// Picks the tile, or the value, of the cell at `at`, and paints with
    /// it: an empty cell's picks nothing.
    fn pick(&mut self, at: Vec2) {
        let Some(layer) = self.layers().get(self.layer) else {
            return;
        };
        let Some(cell) = edit::cell_at(layer, at) else {
            return;
        };
        match Editable::of(layer) {
            Editable::Tiles => match edit::tile_at(layer, cell) {
                Some(tile) => self.tile = Some(tile),
                None => return,
            },
            Editable::Cells => match edit::cell_value(layer, cell) {
                Some(value) if value != 0 => self.value = value,
                _ => return,
            },
            Editable::Entities | Editable::No(_) => return,
        }
        self.tool = Tool::Paint;
    }

    /// Picks the entity at `at`, of the layer picked, to drag; or none.
    fn grab(&mut self, at: Vec2) {
        let Some(layer) = self.layers().get(self.layer) else {
            return;
        };
        match edit::entity_under(layer, at) {
            Some(index) => {
                let entity = &layer.entities[index];
                let drag = Drag {
                    iid: entity.iid.clone(),
                    from: at,
                    px: entity.px,
                };
                self.select(Some(drag.iid.clone()));
                self.gesture.drag = Some(drag);
            }
            None => self.select(None),
        }
    }

    /// Moves the entity dragged as the pointer moved to `at`, as part of
    /// the stroke.
    fn move_to(&mut self, at: Vec2) {
        let Some(drag) = &self.gesture.drag else {
            return;
        };
        let Some((index, entity)) = self.selected_entity() else {
            return;
        };
        if self.layers()[index].entities[entity].iid != drag.iid {
            return;
        }
        let grid = self.layers()[index].grid_size;
        let px = edit::dragged_to(drag.px, drag.from, at, grid, self.snap);
        if self.layers()[index].entities[entity].px == px {
            return;
        }
        self.begin_stroke();
        if let Some(layer) = self
            .level
            .layers
            .as_mut()
            .and_then(|layers| layers.get_mut(index))
        {
            edit::move_entity(layer, entity, px);
        }
    }
}

/// Draws the level on `canvas`: its background, its layers shown, the
/// picked layer's grid and the cell under the pointer, and the entity
/// picked.
fn draw(editor: &Editor, ui: &mut Ui<'_>, style: &Style, canvas: Rect) {
    let camera = editor.camera;
    let level = Rect::new(
        Vec2::ZERO,
        Vec2::new(editor.level.width as f32, editor.level.height as f32),
    );
    let place = camera.rect_on(canvas, level);
    let [red, green, blue] = editor.level.background;
    ui.paint_rect(place, Color::rgb(red, green, blue));
    for (index, layer) in editor.layers().iter().enumerate().rev() {
        if editor.hidden.get(index).copied().unwrap_or(false) {
            continue;
        }
        draw_layer(editor, ui, canvas, index, layer);
    }
    ui.paint_outline(grow(place, 1.0), style.line_strong);
    let Some(layer) = editor.layers().get(editor.layer) else {
        return;
    };
    let grid = layer.grid_size.max(1) as f32;
    let editable = Editable::of(layer);
    if grid * camera.zoom >= GRID_FROM && matches!(editable, Editable::Tiles | Editable::Cells) {
        draw_grid(ui, style, canvas, camera, layer);
    }
    if let Some(at) = editor.hover
        && matches!(editable, Editable::Tiles | Editable::Cells)
        && let Some(cell) = edit::cell_at(layer, at)
    {
        ui.paint_outline(
            camera.rect_on(canvas, cell_rect(layer, cell)),
            style.text_secondary,
        );
    }
    if let Some((index, entity)) = editor.selected_entity() {
        let layer = &editor.layers()[index];
        let rect = edit::entity_rect(&layer.entities[entity], layer.offset);
        let rect = grow(camera.rect_on(canvas, rect), 2.0);
        ui.paint_outline(rect, style.accent);
        ui.paint_brackets(grow(rect, 2.0), 6.0);
    }
}

/// Draws one layer: its tiles, its IntGrid's cells, and its entities.
fn draw_layer(editor: &Editor, ui: &mut Ui<'_>, canvas: Rect, index: usize, layer: &LayerInstance) {
    let camera = editor.camera;
    let opacity = layer.opacity.clamp(0.0, 1.0);
    if let Some(tileset) = editor.tileset_of(index)
        && let Some(Ok(image)) = editor.images.get(&tileset.uid)
    {
        for tile in layer.auto_layer_tiles.iter().chain(&layer.grid_tiles) {
            draw_tile(ui, canvas, camera, layer, tileset, image, tile);
        }
    }
    if !layer.int_grid.is_empty() {
        let columns = layer.columns.max(1) as usize;
        for (at, &value) in layer.int_grid.iter().enumerate() {
            if value == 0 {
                continue;
            }
            let cell = [(at % columns) as u32, (at / columns) as u32];
            let rect = camera.rect_on(canvas, cell_rect(layer, cell));
            if rect.intersects(canvas) {
                ui.paint_rect(rect, wash(value_color(value), opacity));
            }
        }
    }
    let definitions = &editor.project().entities;
    for entity in &layer.entities {
        let rect = camera.rect_on(canvas, edit::entity_rect(entity, layer.offset));
        if !rect.intersects(canvas) {
            continue;
        }
        let color = definitions
            .iter()
            .position(|def| def.uid == entity.entity_def)
            .map_or(theme::VALUES[0], |at| {
                theme::VALUES[at % theme::VALUES.len()]
            });
        ui.paint_rect(rect, wash(color, opacity));
        ui.paint_outline(rect, color);
    }
}

/// Draws `tile` of `layer`, from `tileset`'s image, as much of it as the
/// cook kept when it trimmed the image's empty edges.
fn draw_tile(
    ui: &mut Ui<'_>,
    canvas: Rect,
    camera: Camera,
    layer: &LayerInstance,
    tileset: &TilesetDef,
    image: &TileImage,
    tile: &TileInstance,
) {
    let opacity = layer.opacity.clamp(0.0, 1.0);
    let side = tileset.tile_size as f32;
    let at = Vec2::new(
        (tile.px[0] + layer.offset[0]) as f32,
        (tile.px[1] + layer.offset[1]) as f32,
    );
    let source = Rect::from_min_size(
        Vec2::new(tile.src[0] as f32, tile.src[1] as f32),
        Vec2::splat(side),
    );
    let Some(frame) = image.sprite.frame(0) else {
        return;
    };
    let Some(Some((texture, _))) = image.pages.get(frame.page()) else {
        return;
    };
    let kept = Rect::from_min_size(frame.offset().as_vec2(), frame.size().as_vec2());
    let Some(shown) = source.intersection(kept) else {
        return;
    };
    // The part of the tile shown, flipped as it is placed.
    let mut inside = Rect::new(shown.min - source.min, shown.max - source.min);
    if tile.flip & 1 != 0 {
        inside = Rect::new(
            Vec2::new(side - inside.max.x, inside.min.y),
            Vec2::new(side - inside.min.x, inside.max.y),
        );
    }
    if tile.flip & 2 != 0 {
        inside = Rect::new(
            Vec2::new(inside.min.x, side - inside.max.y),
            Vec2::new(inside.max.x, side - inside.min.y),
        );
    }
    let rect = camera.rect_on(canvas, inside.translate(at));
    if !rect.intersects(canvas) {
        return;
    }
    let uv = frame.uv();
    let to_uv = |pixel: Vec2| uv.min + (pixel - kept.min) / kept.size() * uv.size();
    let mut region = Rect::new(to_uv(shown.min), to_uv(shown.max));
    if tile.flip & 1 != 0 {
        std::mem::swap(&mut region.min.x, &mut region.max.x);
    }
    if tile.flip & 2 != 0 {
        std::mem::swap(&mut region.min.y, &mut region.max.y);
    }
    let alpha = (tile.alpha.clamp(0.0, 1.0) * opacity * 255.0).round() as u8;
    ui.paint_image(rect, *texture, region, Color::rgba(255, 255, 255, alpha));
}

/// Lines between the cells of `layer` across its level.
fn draw_grid(ui: &mut Ui<'_>, style: &Style, canvas: Rect, camera: Camera, layer: &LayerInstance) {
    let grid = layer.grid_size.max(1) as f32;
    let corner = Vec2::new(layer.offset[0] as f32, layer.offset[1] as f32);
    let size = Vec2::new(layer.columns as f32, layer.rows as f32) * grid;
    let place = camera.rect_on(canvas, Rect::from_min_size(corner, size));
    let step = grid * camera.zoom;
    for column in 1..layer.columns {
        let x = (place.min.x + column as f32 * step).floor();
        if x >= canvas.min.x && x < canvas.max.x {
            ui.paint_line(
                Vec2::new(x, place.min.y),
                Vec2::new(x, place.max.y - 1.0),
                style.line,
            );
        }
    }
    for row in 1..layer.rows {
        let y = (place.min.y + row as f32 * step).floor();
        if y >= canvas.min.y && y < canvas.max.y {
            ui.paint_line(
                Vec2::new(place.min.x, y),
                Vec2::new(place.max.x - 1.0, y),
                style.line,
            );
        }
    }
}

/// Where `cell` of `layer` is in its level.
fn cell_rect(layer: &LayerInstance, cell: edit::Cell) -> Rect {
    let grid = layer.grid_size.max(1) as f32;
    let at = Vec2::new(
        layer.offset[0] as f32 + cell[0] as f32 * grid,
        layer.offset[1] as f32 + cell[1] as f32 * grid,
    );
    Rect::from_min_size(at, Vec2::splat(grid))
}

/// The color an IntGrid's `value` is drawn in, 1 or more.
pub(crate) fn value_color(value: i64) -> Color {
    let count = theme::VALUES.len() as i64;
    theme::VALUES[(value - 1).rem_euclid(count) as usize]
}

/// `color` as a wash, at `opacity` of [`WASH`].
fn wash(color: Color, opacity: f32) -> Color {
    Color::rgba(color.r, color.g, color.b, (WASH * opacity).round() as u8)
}

/// `rect`, `by` larger on each side.
fn grow(rect: Rect, by: f32) -> Rect {
    Rect::new(rect.min - Vec2::splat(by), rect.max + Vec2::splat(by))
}
