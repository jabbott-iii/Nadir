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

//! The edits the level editor makes, each a change to a layer of the LDtk
//! reader's [`Level`](nadir_codec::ldtk::Level) that M12.10's writer then
//! writes (ADR-0111): tiles and IntGrid cells painted, erased and filled,
//! entities found, placed and moved, and fields' values read from text.
//! Then what the editor shows beside them: the value a field overrides in
//! its entity's prefab, and an iid for a new entity.
//!
//! None of them checks what only the writer can, such as an IntGrid value
//! the layer does not define: the editor writes each edit before it keeps
//! it, and takes it back with the writer's reason when it is refused.

use nadir::scene::PrefabLibrary;
use nadir_codec::json::{self, Value};
use nadir_codec::ldtk::{EntityInstance, LayerInstance, TileInstance, TilesetDef};
use nadir_core::{Pcg32, Rect, Vec2};

/// A cell of a layer: its column and its row, from its top-left one.
pub(crate) type Cell = [u32; 2];

/// The cell of `layer` at `at`, a place in its level in pixels, if the
/// layer has a cell there: its offset is taken off first.
pub(crate) fn cell_at(layer: &LayerInstance, at: Vec2) -> Option<Cell> {
    let grid = layer.grid_size.max(1) as f32;
    let column = ((at.x - layer.offset[0] as f32) / grid).floor();
    let row = ((at.y - layer.offset[1] as f32) / grid).floor();
    // A NaN fails each comparison.
    let inside =
        column >= 0.0 && row >= 0.0 && column < layer.columns as f32 && row < layer.rows as f32;
    inside.then_some([column as u32, row as u32])
}

/// The cells on the line from `from` to `to`, both of them in, in order,
/// into `out`: so that a stroke dragged faster than a cell a frame leaves
/// no gaps.
pub(crate) fn line(from: Cell, to: Cell, out: &mut Vec<Cell>) {
    let (mut x, mut y) = (i64::from(from[0]), i64::from(from[1]));
    let (end_x, end_y) = (i64::from(to[0]), i64::from(to[1]));
    let (dx, dy) = ((end_x - x).abs(), -(end_y - y).abs());
    let (step_x, step_y) = ((end_x - x).signum(), (end_y - y).signum());
    let mut error = dx + dy;
    loop {
        // Each is between two `u32`s.
        out.push([x as u32, y as u32]);
        if x == end_x && y == end_y {
            return;
        }
        let twice = 2 * error;
        if twice >= dy {
            error += dy;
            x += step_x;
        }
        if twice <= dx {
            error += dx;
            y += step_y;
        }
    }
}

/// The top-left corner of `cell` in its layer, in pixels before its
/// offset, if it fits an `i32`.
fn corner(layer: &LayerInstance, cell: Cell) -> Option<[i32; 2]> {
    let side = |at: u32| {
        u64::from(at)
            .checked_mul(u64::from(layer.grid_size))
            .and_then(|px| i32::try_from(px).ok())
    };
    Some([side(cell[0])?, side(cell[1])?])
}

/// The index of `cell` in a layer's cells, row by row.
fn index(layer: &LayerInstance, cell: Cell) -> Option<usize> {
    if cell[0] >= layer.columns || cell[1] >= layer.rows {
        return None;
    }
    let at = u64::from(cell[1]) * u64::from(layer.columns) + u64::from(cell[0]);
    usize::try_from(at).ok()
}

/// The cell whose index is `at`, row by row.
fn cell_of(layer: &LayerInstance, at: usize) -> Cell {
    let columns = layer.columns.max(1) as usize;
    // Each is below the layer's columns or rows.
    [(at % columns) as u32, (at / columns) as u32]
}

/// The tile placed by hand at `cell`, the one drawn last if more are.
pub(crate) fn tile_at(layer: &LayerInstance, cell: Cell) -> Option<u32> {
    let px = corner(layer, cell)?;
    layer
        .grid_tiles
        .iter()
        .rev()
        .find(|tile| tile.px == px)
        .map(|tile| tile.tile)
}

/// Places `tile` of `tileset` at `cell`, unflipped, in place of the tiles
/// there: where the first of them was, or else after the layer's tiles.
/// Whether the layer changed: not for a cell it does not have, a tile the
/// set does not have, or a cell that holds that tile alone.
pub(crate) fn paint_tile(
    layer: &mut LayerInstance,
    tileset: &TilesetDef,
    cell: Cell,
    tile: u32,
) -> bool {
    if index(layer, cell).is_none() {
        return false;
    }
    let Some(px) = corner(layer, cell) else {
        return false;
    };
    let Some(new) = TileInstance::new(tileset, tile, px, 0) else {
        return false;
    };
    let mut there = layer.grid_tiles.iter().filter(|each| each.px == px);
    if let (Some(only), None) = (there.next(), there.next())
        && *only == new
    {
        return false;
    }
    match layer.grid_tiles.iter().position(|each| each.px == px) {
        Some(first) => {
            layer.grid_tiles[first] = new;
            let mut at = 0;
            layer.grid_tiles.retain(|each| {
                let keep = at <= first || each.px != px;
                at += 1;
                keep
            });
        }
        None => layer.grid_tiles.push(new),
    }
    true
}

/// Takes the tiles placed by hand at `cell` away; whether there were any.
pub(crate) fn erase_tile(layer: &mut LayerInstance, cell: Cell) -> bool {
    let Some(px) = corner(layer, cell) else {
        return false;
    };
    let before = layer.grid_tiles.len();
    layer.grid_tiles.retain(|tile| tile.px != px);
    layer.grid_tiles.len() != before
}

/// Fills the cells joined to `start`, across or down, that hold what it
/// holds (the same tile, or none), with `tile` of `tileset`, or empties
/// them when `tile` is `None`. Whether the layer changed.
pub(crate) fn fill_tiles(
    layer: &mut LayerInstance,
    tileset: &TilesetDef,
    start: Cell,
    tile: Option<u32>,
) -> bool {
    let Some(start) = index(layer, start) else {
        return false;
    };
    if let Some(tile) = tile
        && tileset.tile_source(tile).is_none()
    {
        return false;
    }
    // What each cell holds: the tile drawn last there.
    let mut holds: Vec<Option<u32>> = vec![None; cells(layer)];
    let grid = i64::from(layer.grid_size.max(1));
    for placed in &layer.grid_tiles {
        let (x, y) = (i64::from(placed.px[0]), i64::from(placed.px[1]));
        if x % grid != 0 || y % grid != 0 || x < 0 || y < 0 {
            continue;
        }
        if let (Ok(column), Ok(row)) = (u32::try_from(x / grid), u32::try_from(y / grid))
            && let Some(at) = index(layer, [column, row])
        {
            holds[at] = Some(placed.tile);
        }
    }
    let target = holds[start];
    if target == tile {
        return false;
    }
    let filled = flood(layer, start, |at| holds[at] == target);
    let in_fill = |placed: &TileInstance| {
        let (x, y) = (i64::from(placed.px[0]), i64::from(placed.px[1]));
        x % grid == 0
            && y % grid == 0
            && u32::try_from(x / grid)
                .ok()
                .zip(u32::try_from(y / grid).ok())
                .and_then(|(column, row)| index(layer, [column, row]))
                .is_some_and(|at| filled[at])
    };
    let kept: Vec<TileInstance> = layer
        .grid_tiles
        .iter()
        .filter(|placed| !in_fill(placed))
        .copied()
        .collect();
    layer.grid_tiles = kept;
    if let Some(tile) = tile {
        for (at, _) in filled.iter().enumerate().filter(|(_, in_it)| **in_it) {
            let cell = cell_of(layer, at);
            if let Some(px) = corner(layer, cell)
                && let Some(new) = TileInstance::new(tileset, tile, px, 0)
            {
                layer.grid_tiles.push(new);
            }
        }
    }
    true
}

/// How many cells `layer` has.
fn cells(layer: &LayerInstance) -> usize {
    usize::try_from(u64::from(layer.columns) * u64::from(layer.rows)).unwrap_or(0)
}

/// The cells joined to `start` across or down through cells that `same`
/// takes, `start` among them, by index.
fn flood(layer: &LayerInstance, start: usize, same: impl Fn(usize) -> bool) -> Vec<bool> {
    let count = cells(layer);
    let mut filled = vec![false; count];
    if start >= count {
        return filled;
    }
    let mut stack = vec![start];
    filled[start] = true;
    while let Some(at) = stack.pop() {
        let [column, row] = cell_of(layer, at);
        let neighbors = [
            column.checked_sub(1).map(|x| [x, row]),
            Some([column + 1, row]),
            row.checked_sub(1).map(|y| [column, y]),
            Some([column, row + 1]),
        ];
        for next in neighbors.into_iter().flatten() {
            if let Some(next) = index(layer, next)
                && !filled[next]
                && same(next)
            {
                filled[next] = true;
                stack.push(next);
            }
        }
    }
    filled
}

/// The IntGrid value of `cell`: 0 when it is empty.
pub(crate) fn cell_value(layer: &LayerInstance, cell: Cell) -> Option<i64> {
    index(layer, cell).and_then(|at| layer.int_grid.get(at).copied())
}

/// Sets the IntGrid value of `cell`; whether it changed.
pub(crate) fn set_cell(layer: &mut LayerInstance, cell: Cell, value: i64) -> bool {
    match index(layer, cell).and_then(|at| layer.int_grid.get_mut(at)) {
        Some(old) if *old != value => {
            *old = value;
            true
        }
        _ => false,
    }
}

/// Sets each cell joined to `start`, across or down, that holds its value,
/// to `value`; whether any changed.
pub(crate) fn fill_cells(layer: &mut LayerInstance, start: Cell, value: i64) -> bool {
    let Some(target) = cell_value(layer, start) else {
        return false;
    };
    if target == value || layer.int_grid.len() != cells(layer) {
        return false;
    }
    let Some(start) = index(layer, start) else {
        return false;
    };
    let grid = &layer.int_grid;
    let filled = flood(layer, start, |at| grid[at] == target);
    for (cell, in_fill) in layer.int_grid.iter_mut().zip(filled) {
        if in_fill {
            *cell = value;
        }
    }
    true
}

/// Where `entity` covers its level, in pixels: its size about its pivot,
/// with its layer's `offset`.
pub(crate) fn entity_rect(entity: &EntityInstance, offset: [i32; 2]) -> Rect {
    let size = Vec2::new(entity.width as f32, entity.height as f32);
    let pivot = Vec2::new(entity.pivot[0], entity.pivot[1]);
    let at = Vec2::new(
        entity.px[0] as f32 + offset[0] as f32,
        entity.px[1] as f32 + offset[1] as f32,
    );
    Rect::from_min_size(at - pivot * size, size)
}

/// The index of the entity of `layer` at `at`, a place in its level: the
/// one drawn last of those there.
pub(crate) fn entity_under(layer: &LayerInstance, at: Vec2) -> Option<usize> {
    layer
        .entities
        .iter()
        .rposition(|entity| entity_rect(entity, layer.offset).contains(at))
}

/// The place, before `layer`'s offset, for an entity of `pivot` whose
/// pivot is put at `at` in the level: with `snap`, as LDtk snaps one to
/// the grid, its pivot at the same place in the cell under `at` as in the
/// entity (the bottom middle of the cell for a pivot of `[0.5, 1]`); or
/// else at `at`, rounded to whole pixels.
pub(crate) fn place_at(layer: &LayerInstance, pivot: [f32; 2], at: Vec2, snap: bool) -> [i32; 2] {
    let grid = layer.grid_size.max(1) as f32;
    let local = at - Vec2::new(layer.offset[0] as f32, layer.offset[1] as f32);
    let side = |value: f32, pivot: f32| {
        let px = if snap {
            ((value / grid).floor() + pivot) * grid
        } else {
            value
        };
        whole(px.round())
    };
    [side(local.x, pivot[0]), side(local.y, pivot[1])]
}

/// Where an entity that was at `start` when the pointer was pressed at
/// `from` goes with the pointer at `at`, places in the level: as far as the
/// pointer moved, in whole pixels, or with `snap`, in whole cells of
/// `grid`.
pub(crate) fn dragged_to(start: [i32; 2], from: Vec2, at: Vec2, grid: u32, snap: bool) -> [i32; 2] {
    let step = if snap { grid.max(1) as f32 } else { 1.0 };
    let moved = at - from;
    let axis = |start: i32, moved: f32| start.saturating_add(whole((moved / step).round() * step));
    [axis(start[0], moved.x), axis(start[1], moved.y)]
}

/// Moves the entity of index `index` of `layer` to `px`, before the layer's
/// offset, and into the cell LDtk gives that place, as the writer writes
/// it: on each axis, the place, less one where the pivot is at the
/// entity's far edge, over the grid, toward zero. Whether it moved.
pub(crate) fn move_entity(layer: &mut LayerInstance, index: usize, px: [i32; 2]) -> bool {
    let grid = i64::from(layer.grid_size.max(1));
    let Some(entity) = layer.entities.get_mut(index) else {
        return false;
    };
    if entity.px == px {
        return false;
    }
    let axis = |place: i32, pivot: f32| {
        let place = i64::from(place) - i64::from(pivot == 1.0);
        // An `i32` over a grid of 1 or more, so within an `i32` but for
        // `i32::MIN - 1` over 1.
        i32::try_from(place / grid).unwrap_or(i32::MIN)
    };
    entity.cell = [axis(px[0], entity.pivot[0]), axis(px[1], entity.pivot[1])];
    entity.px = px;
    true
}

/// `value` as an `i32`, held to its range; 0 for a NaN.
fn whole(value: f32) -> i32 {
    if value.is_nan() {
        0
    } else {
        // `as` saturates, and the value is whole.
        value as i32
    }
}

/// How the editor edits a field's value, by its LDtk type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldKind {
    /// `Int`: a whole number, or none.
    Int,
    /// `Float`: a number, or none.
    Float,
    /// `Bool`: a box ticked or not.
    Bool,
    /// `String` and `Multilines`: text, the empty string among it.
    Text,
    /// `FilePath`: a path, or none.
    FilePath,
    /// A local or external enum: one of its values by name, or none.
    Enum,
    /// A type the writer does not write: arrays, colors, points, entity
    /// references and tiles. Shown, not edited.
    Other,
}

/// How a field of the LDtk type `kind` is edited.
pub(crate) fn field_kind(kind: &str) -> FieldKind {
    match kind {
        "Int" => FieldKind::Int,
        "Float" => FieldKind::Float,
        "Bool" => FieldKind::Bool,
        "String" | "Multilines" => FieldKind::Text,
        "FilePath" => FieldKind::FilePath,
        _ if kind.starts_with("LocalEnum.") || kind.starts_with("ExternEnum.") => FieldKind::Enum,
        _ => FieldKind::Other,
    }
}

/// A field's value as its text field shows it: no value is empty, and text
/// is itself, without quotes.
pub(crate) fn field_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => json::to_string_compact(other),
    }
}

/// Why a field's text is not a value of its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldError {
    /// A field of whole numbers given another text.
    WholeWanted,
    /// A field of numbers given another text, or one too large.
    NumberWanted,
    /// A type whose value is not typed: a box, or one the editor does not
    /// edit.
    Untyped,
}

impl FieldError {
    /// What the inspector says of it.
    pub(crate) fn message(self) -> &'static str {
        match self {
            Self::WholeWanted => "not a whole number",
            Self::NumberWanted => "not a number",
            Self::Untyped => "not edited as text",
        }
    }
}

/// The value of a field of `kind` that `text` gives: none for an empty
/// number, path or enum value, and for a string, the text as it is.
///
/// # Errors
///
/// [`FieldError::WholeWanted`] or [`FieldError::NumberWanted`] for a number
/// that is not one, and [`FieldError::Untyped`] for a box or a type the
/// editor does not edit.
pub(crate) fn parse_field(kind: FieldKind, text: &str) -> Result<Value, FieldError> {
    let trimmed = text.trim();
    match kind {
        FieldKind::Int if trimmed.is_empty() => Ok(Value::Null),
        FieldKind::Int => trimmed
            .parse::<i64>()
            .map(Value::Int)
            .map_err(|_| FieldError::WholeWanted),
        FieldKind::Float if trimmed.is_empty() => Ok(Value::Null),
        FieldKind::Float => match trimmed.parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(Value::Float(number)),
            _ => Err(FieldError::NumberWanted),
        },
        FieldKind::Text => Ok(Value::String(text.to_string())),
        FieldKind::FilePath | FieldKind::Enum if trimmed.is_empty() => Ok(Value::Null),
        FieldKind::FilePath => Ok(Value::String(text.to_string())),
        FieldKind::Enum => Ok(Value::String(trimmed.to_string())),
        FieldKind::Bool | FieldKind::Other => Err(FieldError::Untyped),
    }
}

/// What a field of an entity overrides in the prefab the entity spawns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PrefabValue {
    /// The prefab's value, from it or the prefabs it extends, as compact
    /// JSON.
    Value(String),
    /// None of them gives it: the type's default.
    Default,
    /// Its name is not `Component__field`, which the cook refuses.
    NotAnOverride,
    /// The prefab cannot be read: why.
    Missing(String),
}

/// What the field `field` of an entity that spawns the prefab `prefab`
/// overrides there, through `library`: `Health__max` names the member
/// `max` of the component `Health`, and `Health__max__x` its member `x`,
/// whose value is the last of the prefab's chain to give it, the furthest
/// base first, as a spawn applies them.
pub(crate) fn prefab_value(library: &PrefabLibrary, prefab: &str, field: &str) -> PrefabValue {
    let mut path = field.split("__");
    let component = path.next().unwrap_or_default();
    let members: Vec<&str> = path.collect();
    if component.is_empty() || members.is_empty() || members.iter().any(|name| name.is_empty()) {
        return PrefabValue::NotAnOverride;
    }
    let chain = match library.chain(prefab) {
        Ok(chain) => chain,
        Err(error) => return PrefabValue::Missing(error.to_string()),
    };
    let mut found = None;
    for each in chain {
        let value = each
            .components()
            .iter()
            .find(|(name, _)| name == component)
            .map(|(_, value)| value);
        let at = members
            .iter()
            .try_fold(value, |value, member| Some(value?.get(member)))
            .flatten();
        if at.is_some() {
            found = at;
        }
    }
    found.map_or(PrefabValue::Default, |value| {
        PrefabValue::Value(json::to_string_compact(value))
    })
}

/// An LDtk identifier in snake_case, as the cook names the prefab an
/// entity spawns (`docs/subsystems/assets-and-codecs.md`, "LDtk levels"):
/// `BigRock` → `big_rock`, `HTTPGate` → `http_gate`. An uppercase letter
/// starts a word after a lowercase letter or a digit, or before a
/// lowercase letter after an uppercase one. The cook's own is not linked
/// (ADR-0109); the tests hold the two to the same examples.
pub(crate) fn snake_case(identifier: &str) -> String {
    let chars: Vec<char> = identifier.chars().collect();
    let mut name = String::with_capacity(identifier.len() + 4);
    for (at, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() {
            let before = at.checked_sub(1).and_then(|before| chars.get(before));
            let after = chars.get(at + 1);
            let starts = match before {
                Some(b) if b.is_ascii_lowercase() || b.is_ascii_digit() => true,
                Some(b) if b.is_ascii_uppercase() => after.is_some_and(char::is_ascii_lowercase),
                _ => false,
            };
            if starts {
                name.push('_');
            }
            name.push(c.to_ascii_lowercase());
        } else {
            name.push(c);
        }
    }
    name
}

/// A new instance id for an entity, in LDtk's shape: a random version 4
/// UUID, in lowercase hexadecimal.
pub(crate) fn new_iid(rng: &mut Pcg32) -> String {
    let words = [
        rng.next_u32(),
        rng.next_u32(),
        rng.next_u32(),
        rng.next_u32(),
    ];
    // The version, 4, in the third group's first digit, and the variant,
    // 8 to b, in the fourth's.
    let third = (words[1] & 0x0fff) | 0x4000;
    let fourth = ((words[2] >> 16) & 0x3fff) | 0x8000;
    format!(
        "{:08x}-{:04x}-{third:04x}-{fourth:04x}-{:04x}{:08x}",
        words[0],
        words[1] >> 16,
        words[2] & 0xffff,
        words[3]
    )
}

#[cfg(test)]
mod tests;
