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

//! The LDtk writer: a project's levels written back with their edits, into
//! the text of their files as read (`docs/subsystems/assets-and-codecs.md`,
//! "LDtk writer"; ADR-0111).
//!
//! It compares the level it is given with the level the file holds, and
//! replaces, in the file's text, only the text of the members whose values
//! changed. Each member it writes is one LDtk 1.5.3 reads when it opens the
//! file, or one this crate's reader reads, as LDtk computes it: LDtk reads
//! no member whose name starts with `__`, and computes them again when it
//! saves.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;

use super::{
    At, EntityDef, EntityInstance, ErrorKind, FieldInstance, LayerDef, LayerInstance, LayerKind,
    Level, LevelReader, Project, TileInstance, TilesetDef, Uids, grid_fits, read_project,
};
use crate::json::{self, Span, Value};
use crate::reading::list_for;
use crate::{CodecError, Limits};

/// An LDtk project read for writing: its text, where each of its values is,
/// and the [`Project`] the reader makes of it.
///
/// It opens every project [`parse_project`](super::parse_project) reads.
/// [`Writer::write`] writes one of its levels, edited, into the project's
/// text, or into its level file's for a level saved apart. A writer keeps
/// the text it was made from: to write a second level after the first, make
/// a writer of the project's new text.
///
/// ```
/// use nadir_codec::Limits;
/// use nadir_codec::json::Value;
/// use nadir_codec::ldtk::Writer;
///
/// # let text = include_str!("../../tests/ldtk/project.ldtk");
/// let writer = Writer::new(text, Limits::default())?;
/// let mut level = writer.project().levels[0].clone();
/// // Nothing edited: the project's text, byte for byte.
/// assert_eq!(writer.write(&level, None)?.project, text);
///
/// // The rock's first field, `Health__max`, set to 5.
/// let layers = level.layers.as_mut().expect("the level's layers");
/// let rock = layers
///     .iter_mut()
///     .flat_map(|layer| layer.entities.iter_mut())
///     .find(|entity| entity.identifier == "Rock")
///     .expect("a rock");
/// rock.fields[0].value = Value::Int(5);
/// let written = writer.write(&level, None)?;
/// // LDtk reads the value from `realEditorValues`, and the cook from
/// // `__value`.
/// assert!(written.project.contains(r#""realEditorValues": [{ "id": "V_Int", "params": [5] }]"#));
/// let read = nadir_codec::ldtk::parse_project(&written.project, Limits::default())?;
/// assert_eq!(read.levels[0], level);
/// # Ok::<(), nadir_codec::CodecError>(())
/// ```
#[derive(Debug)]
pub struct Writer {
    text: String,
    value: Value,
    span: Span,
    project: Project,
    limits: Limits,
    entity_uids: Uids,
    layer_uids: Uids,
    /// The uids of the layer definitions that auto-layer rules make tiles
    /// of or read the cells of, sorted.
    ruled: Vec<i64>,
    /// Whether a rule reads cells of a layer the writer cannot name, so
    /// that each IntGrid is taken as read by rules.
    every_int_grid_ruled: bool,
    /// Whether entities have their place in the world, `__worldX` and
    /// `__worldY`, which LDtk writes in a free or GridVania layout.
    world_places: bool,
}

/// The files of a level written with its edits, by [`Writer::write`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Written {
    /// The project's text: as read, but for a level kept in it, and for
    /// the size of a level saved apart, which the project gives too.
    pub project: String,
    /// The level file's text, for a level saved apart.
    pub level_file: Option<String>,
}

impl Writer {
    /// Reads an LDtk project for writing, as
    /// [`parse_project`](super::parse_project) reads it, within `limits`,
    /// which also bound the level files it writes.
    ///
    /// # Errors
    ///
    /// As [`parse_project`](super::parse_project): a writer is made of each
    /// project it reads.
    pub fn new(text: &str, limits: Limits) -> Result<Self, CodecError> {
        let (value, span) = json::parse_spans(text, limits)?;
        let project = read_project(&value, limits)?;
        // What LDtk's rules use, read leniently: a writer is made of every
        // project the reader reads, and a member it cannot read counts as
        // rules, so that their layers are left to LDtk.
        let raw_layers = value
            .get("defs")
            .and_then(|defs| defs.get("layers"))
            .and_then(Value::as_array)
            .unwrap_or_default();
        let mut ruled = Vec::new();
        let mut every_int_grid_ruled = false;
        for (definition, raw) in project.layers.iter().zip(raw_layers) {
            let has_rules = match raw.get("autoRuleGroups") {
                None | Some(Value::Null) => false,
                Some(Value::Array(groups)) => !groups.is_empty(),
                Some(_) => true,
            };
            if !has_rules {
                continue;
            }
            ruled.push(definition.uid);
            if definition.kind == LayerKind::AutoLayer {
                match raw.get("autoSourceLayerDefUid") {
                    Some(Value::Int(source)) => ruled.push(*source),
                    None | Some(Value::Null) => {}
                    Some(_) => every_int_grid_ruled = true,
                }
            }
        }
        ruled.sort_unstable();
        let world_places = matches!(
            value.get("worldLayout").and_then(Value::as_str),
            Some("Free" | "GridVania")
        );
        Ok(Self {
            text: text.to_string(),
            entity_uids: Uids::of(&project.entities, |entity| entity.uid),
            layer_uids: Uids::of(&project.layers, |layer| layer.uid),
            value,
            span,
            project,
            limits,
            ruled,
            every_int_grid_ruled,
            world_places,
        })
    }

    /// The project, as [`parse_project`](super::parse_project) reads it.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// A new entity of the definition of uid `definition`, as LDtk places
    /// one in `layer`: of its definition's size and pivot, with its pivot at
    /// `px`, in the cell LDtk gives it, and each of its definition's fields,
    /// in their order, with the value LDtk gives a field that is not set.
    /// `iid` is its instance id, which no other instance of the project may
    /// have.
    ///
    /// # Errors
    ///
    /// [`CodecError::Ldtk`]: [`ErrorKind::NotAnEntityLayer`] if `layer` is
    /// not an entities layer; [`ErrorKind::NoSuchEntity`] if the project
    /// has no definition of `definition`; and, naming the definition's
    /// member, [`ErrorKind::UnsupportedField`] for a field of a type the
    /// writer does not write, or an error for a field definition it cannot
    /// read.
    pub fn entity(
        &self,
        layer: &LayerInstance,
        definition: i64,
        iid: &str,
        px: [i32; 2],
    ) -> Result<EntityInstance, CodecError> {
        let root = At::Root;
        if layer.kind != LayerKind::Entities {
            return Err(At::Member(&root, "layerInstances").error(ErrorKind::NotAnEntityLayer));
        }
        let index = self.entity_index(definition, &root)?;
        let def = &self.project.entities[index];
        let raw = RawEntityDef::of(self, index)?;
        let mut fields = list_for(raw.fields.len());
        for field in &raw.fields {
            fields.push(FieldInstance {
                identifier: field.identifier.to_string(),
                kind: field.kind.to_string(),
                value: field.unset()?,
            });
        }
        Ok(EntityInstance {
            identifier: def.identifier.clone(),
            iid: iid.to_string(),
            entity_def: def.uid,
            px,
            cell: self.cell(layer, def, px, &root)?,
            pivot: def.pivot,
            width: def.width,
            height: def.height,
            fields,
        })
    }

    /// `level`, of this project, made `width` × `height` pixels as LDtk
    /// resizes a level from its top-left corner: each layer of the cells
    /// that size gives it; an IntGrid's cells and the tiles placed by hand
    /// kept where they are, those outside dropped, and the new cells empty;
    /// and each entity outside the level dropped, but for one whose
    /// definition allows it out of bounds (`allowOutOfBounds`).
    ///
    /// # Errors
    ///
    /// [`CodecError::Ldtk`], naming where in `level`:
    /// [`ErrorKind::OutOfRange`] for a side of 0;
    /// [`ErrorKind::SavedApart`] for a level without its layers, which its
    /// level file has; [`ErrorKind::AutoRules`] for a layer of tiles made by
    /// LDtk's auto-layer rules, or whose cells they read;
    /// [`ErrorKind::NotEditable`] for a layer offset by a cell or more,
    /// which LDtk would move; and [`ErrorKind::TooManyCells`] for a layer
    /// that would have more cells than `max_entries`.
    pub fn resize(&self, level: &Level, width: u32, height: u32) -> Result<Level, CodecError> {
        let root = At::Root;
        for (side, name) in [(width, "pxWid"), (height, "pxHei")] {
            if side == 0 {
                return Err(At::Member(&root, name).error(ErrorKind::OutOfRange {
                    min: 1,
                    max: i64::from(u32::MAX),
                }));
            }
        }
        let layers_at = At::Member(&root, "layerInstances");
        let Some(layers) = &level.layers else {
            return Err(layers_at.error(ErrorKind::SavedApart));
        };
        let mut resized = level.clone();
        resized.width = width;
        resized.height = height;
        let mut new_layers = list_for(layers.len());
        for (index, layer) in layers.iter().enumerate() {
            let at = At::Item(&layers_at, index);
            let def = self.layer_def(layer, &at)?;
            if self.is_ruled(def) || !layer.auto_layer_tiles.is_empty() {
                return Err(at.error(ErrorKind::AutoRules));
            }
            let [columns, rows] = cells_at([width, height], layer, def, &at)?;
            let cells = grid_fits(columns, rows, self.limits, &at)?;
            let mut new = layer.clone();
            new.columns = columns;
            new.rows = rows;
            if layer.kind == LayerKind::IntGrid {
                let mut int_grid = list_for(usize::try_from(cells).unwrap_or(usize::MAX));
                for y in 0..rows {
                    for x in 0..columns {
                        let old = if x < layer.columns && y < layer.rows {
                            let at = u64::from(y) * u64::from(layer.columns) + u64::from(x);
                            usize::try_from(at)
                                .ok()
                                .and_then(|at| layer.int_grid.get(at))
                                .copied()
                                .unwrap_or(0)
                        } else {
                            0
                        };
                        int_grid.push(old);
                    }
                }
                new.int_grid = int_grid;
            }
            let grid = i64::from(def.grid_size);
            let inside = |px: [i32; 2]| {
                let x = i64::from(px[0]);
                let y = i64::from(px[1]);
                (0..i64::from(columns) * grid).contains(&x)
                    && (0..i64::from(rows) * grid).contains(&y)
            };
            new.grid_tiles.retain(|tile| inside(tile.px));
            new.entities.retain(|entity| {
                let in_level = (0..i64::from(width)).contains(&i64::from(entity.px[0]))
                    && (0..i64::from(height)).contains(&i64::from(entity.px[1]));
                in_level || self.allows_out_of_bounds(entity.entity_def)
            });
            new_layers.push(new);
        }
        resized.layers = Some(new_layers);
        Ok(resized)
    }

    /// Writes `level`, one of the project's levels by its `iid`, with its
    /// edits: into the project's text, or, for a level saved apart, into
    /// `level_file`, the text of its level file, and its size into the
    /// project's text too.
    ///
    /// What may differ from the level as read: its size, with each layer's
    /// cells as LDtk gives them at that size; an IntGrid's cells; the
    /// tiles placed by hand in a tile layer; and an entities layer's
    /// entities, added (made with [`Writer::entity`]), moved, deleted, or
    /// with other field values. An entity's `cell` is not read: the writer
    /// writes the cell LDtk gives its place. The rest of the files is
    /// written as read, and with no edit, the files are their texts as
    /// read.
    ///
    /// # Errors
    ///
    /// [`CodecError::Json`] if `level_file` is not JSON, and a
    /// [`CodecError::Ldtk`] naming where, in the level as written: as
    /// [`LevelReader::parse`] for a level file it does not read;
    /// [`ErrorKind::NoSuchLevel`] for a level the project does not have;
    /// [`ErrorKind::SavedApart`], [`ErrorKind::NotSavedApart`] or
    /// [`ErrorKind::WrongLevelFile`] when `level_file` is not the level's
    /// file; [`ErrorKind::NotEditable`] for any other change;
    /// [`ErrorKind::AutoRules`] for a change to a layer of tiles made by
    /// LDtk's rules, or whose cells they read; and each check of a value
    /// written, below.
    ///
    /// - Size: [`ErrorKind::OutOfRange`] for a side of 0,
    ///   [`ErrorKind::CellCount`] for a layer of other cells than the size
    ///   gives it, and [`ErrorKind::NotEditable`] for one offset by a cell
    ///   or more.
    /// - Cells: [`ErrorKind::WrongLength`] for other than one a cell, and
    ///   [`ErrorKind::NoSuchIntGridValue`].
    /// - Tiles: [`ErrorKind::NoSuchTile`], [`ErrorKind::OutOfRange`] for a
    ///   flip, [`ErrorKind::NotOpaque`], [`ErrorKind::OffGrid`] and
    ///   [`ErrorKind::WrongSource`].
    /// - Entities: [`ErrorKind::NotAnEntityLayer`],
    ///   [`ErrorKind::NoSuchEntity`], [`ErrorKind::DuplicateIid`], and a
    ///   size, pivot or fields not its definition's.
    /// - Field values: [`ErrorKind::UnsupportedField`],
    ///   [`ErrorKind::NoSuchField`], [`ErrorKind::WrongType`],
    ///   [`ErrorKind::OutOfRange`] for an `Int` past an `i32`,
    ///   [`ErrorKind::NotNullable`], [`ErrorKind::EscapedString`], and
    ///   [`ErrorKind::UnknownValue`] for a value its enum does not have.
    pub fn write(&self, level: &Level, level_file: Option<&str>) -> Result<Written, CodecError> {
        let root = At::Root;
        let levels_at = At::Member(&root, "levels");
        let Some(index) = self
            .project
            .levels
            .iter()
            .position(|known| known.iid == level.iid)
        else {
            return Err(levels_at.error(ErrorKind::NoSuchLevel {
                iid: level.iid.clone(),
            }));
        };
        let entry_at = At::Item(&levels_at, index);
        let entry = self
            .root()
            .member("levels")
            .and_then(|levels| levels.item(index))
            .expect("the reader read the level there");
        let read = &self.project.levels[index];
        match (read.layers.is_some(), level_file) {
            (true, None) => {
                let file = File {
                    text: &self.text,
                    root: self.root(),
                    project_iids: None,
                };
                let splices = self.level_splices(&file, entry, read, level, &entry_at)?;
                Ok(Written {
                    project: spliced(&self.text, 0, splices),
                    level_file: None,
                })
            }
            (false, Some(text)) => {
                let (value, span) = json::parse_spans(text, self.limits)?;
                let read = LevelReader::new(&self.project).read(&value, self.limits)?;
                if read.iid != level.iid {
                    return Err(
                        At::Member(&root, "iid").error(ErrorKind::WrongLevelFile { iid: read.iid })
                    );
                }
                let file = File {
                    text,
                    root: Node {
                        value: &value,
                        span: &span,
                    },
                    project_iids: Some(self.root()),
                };
                let splices = self.level_splices(&file, file.root, &read, level, &root)?;
                let level_file = spliced(text, 0, splices);
                let mut size = Vec::new();
                if [read.width, read.height] != [level.width, level.height] {
                    size_splices(entry, level, &entry_at, &mut size)?;
                }
                Ok(Written {
                    project: spliced(&self.text, 0, size),
                    level_file: Some(level_file),
                })
            }
            (true, Some(_)) => Err(entry_at.error(ErrorKind::NotSavedApart)),
            (false, None) => Err(entry_at.error(ErrorKind::SavedApart)),
        }
    }

    fn root(&self) -> Node<'_> {
        Node {
            value: &self.value,
            span: &self.span,
        }
    }

    /// Whether LDtk's rules make tiles of the layer, or read its cells.
    fn is_ruled(&self, def: &LayerDef) -> bool {
        self.ruled.binary_search(&def.uid).is_ok()
            || (self.every_int_grid_ruled && def.kind == LayerKind::IntGrid)
    }

    /// The definition of `layer`, of the project.
    fn layer_def(&self, layer: &LayerInstance, at: &At<'_>) -> Result<&LayerDef, CodecError> {
        self.layer_uids
            .find(layer.layer_def)
            .map(|index| &self.project.layers[index])
            .ok_or_else(|| {
                At::Member(at, "layerDefUid").error(ErrorKind::NoSuchLayer {
                    uid: layer.layer_def,
                })
            })
    }

    /// The place, among the project's entity definitions, of `uid`.
    fn entity_index(&self, uid: i64, at: &At<'_>) -> Result<usize, CodecError> {
        self.entity_uids
            .find(uid)
            .ok_or_else(|| At::Member(at, "defUid").error(ErrorKind::NoSuchEntity { uid }))
    }

    /// Whether the entity definition of `uid` lets its entities be out of
    /// their level (`allowOutOfBounds`).
    fn allows_out_of_bounds(&self, uid: i64) -> bool {
        self.entity_uids.find(uid).is_some_and(|index| {
            self.raw_entity_def(index)
                .and_then(|def| def.value.get("allowOutOfBounds"))
                .and_then(Value::as_bool)
                == Some(true)
        })
    }

    /// The JSON of the entity definition at `index`.
    fn raw_entity_def(&self, index: usize) -> Option<Node<'_>> {
        self.root().member("defs")?.member("entities")?.item(index)
    }

    /// The cell LDtk gives an entity of `def` with its pivot at `px` in
    /// `layer`: its place, less one on an axis where its pivot is 1, over
    /// the layer's cell size, rounded toward zero.
    fn cell(
        &self,
        layer: &LayerInstance,
        def: &EntityDef,
        px: [i32; 2],
        at: &At<'_>,
    ) -> Result<[i32; 2], CodecError> {
        let grid = i64::from(self.layer_def(layer, at)?.grid_size);
        let axis = |place: i32, pivot: f32| {
            let place = i64::from(place) - i64::from(pivot == 1.0);
            i32::try_from(place / grid).map_err(|_| {
                At::Member(at, "px").error(ErrorKind::OutOfRange {
                    min: i64::from(i32::MIN),
                    max: i64::from(i32::MAX),
                })
            })
        };
        Ok([axis(px[0], def.pivot[0])?, axis(px[1], def.pivot[1])?])
    }

    /// The splices that write `edited` over `read`, the level at `node` of
    /// `file`.
    fn level_splices(
        &self,
        file: &File<'_>,
        node: Node<'_>,
        read: &Level,
        edited: &Level,
        at: &At<'_>,
    ) -> Result<Vec<Splice>, CodecError> {
        let unchanged = [
            (read.identifier == edited.identifier, "identifier"),
            (read.uid == edited.uid, "uid"),
            (read.world == edited.world, "worldX"),
            (read.background == edited.background, "__bgColor"),
            (
                read.external_path == edited.external_path,
                "externalRelPath",
            ),
            (read.fields == edited.fields, "fieldInstances"),
        ];
        not_edited(&unchanged, at)?;
        let mut splices = Vec::new();
        let resized = [read.width, read.height] != [edited.width, edited.height];
        if resized {
            size_splices(node, edited, at, &mut splices)?;
        }
        let layers_at = At::Member(at, "layerInstances");
        match (&read.layers, &edited.layers) {
            (Some(read_layers), Some(edited_layers))
                if read_layers.len() == edited_layers.len() =>
            {
                let list = node.require("layerInstances", at)?;
                let pairs = read_layers.iter().zip(edited_layers);
                for (index, (read_layer, edited_layer)) in pairs.enumerate() {
                    let layer = Layer {
                        file,
                        node: list.item(index).expect("the reader read the layer there"),
                        read: read_layer,
                        edited: edited_layer,
                        level: edited,
                        resized,
                    };
                    let at = At::Item(&layers_at, index);
                    self.layer_splices(&layer, &at, &mut splices)?;
                }
                Ok(splices)
            }
            _ => Err(layers_at.error(ErrorKind::NotEditable)),
        }
    }

    /// Adds the splices that write a layer's edits.
    fn layer_splices(
        &self,
        layer: &Layer<'_, '_>,
        at: &At<'_>,
        splices: &mut Vec<Splice>,
    ) -> Result<(), CodecError> {
        let (read, edited, level) = (layer.read, layer.edited, layer.level);
        let unchanged = [
            (read.identifier == edited.identifier, "__identifier"),
            (read.kind == edited.kind, "__type"),
            (read.layer_def == edited.layer_def, "layerDefUid"),
            (read.grid_size == edited.grid_size, "__gridSize"),
            (read.opacity == edited.opacity, "__opacity"),
            (read.offset == edited.offset, "__pxTotalOffsetX"),
            (read.own_offset == edited.own_offset, "pxOffsetX"),
            (read.tileset == edited.tileset, "__tilesetDefUid"),
            (read.visible == edited.visible, "visible"),
            (
                read.auto_layer_tiles == edited.auto_layer_tiles,
                "autoLayerTiles",
            ),
        ];
        not_edited(&unchanged, at)?;
        let def = self.layer_def(read, at)?;
        let ruled = self.is_ruled(def) || !read.auto_layer_tiles.is_empty();
        let [columns, rows] = if layer.resized {
            if ruled {
                return Err(at.error(ErrorKind::AutoRules));
            }
            let [columns, rows] = cells_at([level.width, level.height], read, def, at)?;
            grid_fits(columns, rows, self.limits, at)?;
            if [edited.columns, edited.rows] != [columns, rows] {
                return Err(At::Member(at, "__cWid").error(ErrorKind::CellCount { columns, rows }));
            }
            for (old, new, name) in [
                (read.columns, columns, "__cWid"),
                (read.rows, rows, "__cHei"),
            ] {
                if old != new {
                    let member = layer.node.require(name, at)?;
                    splices.push(Splice::new(member, new.to_string()));
                }
            }
            [columns, rows]
        } else {
            if [edited.columns, edited.rows] != [read.columns, read.rows] {
                return Err(At::Member(at, "__cWid").error(ErrorKind::NotEditable));
            }
            [read.columns, read.rows]
        };
        let grid = Grid {
            size: def.grid_size,
            columns,
            rows,
        };
        if read.int_grid != edited.int_grid {
            self.int_grid_splice(layer, def, ruled, grid, at, splices)?;
        }
        // Tiles as read, in a layer of other cells: their `d` counts the
        // cells across, and a tile past the last row is off the grid.
        let regridded =
            !read.grid_tiles.is_empty() && (columns != read.columns || rows < read.rows);
        if read.grid_tiles != edited.grid_tiles || regridded {
            self.tiles_splice(layer, def, grid, at, splices)?;
        }
        if read.entities != edited.entities {
            self.entities_splice(layer, def, at, splices)?;
        }
        Ok(())
    }

    /// Adds the splice of a layer's IntGrid cells.
    fn int_grid_splice(
        &self,
        layer: &Layer<'_, '_>,
        def: &LayerDef,
        ruled: bool,
        grid: Grid,
        at: &At<'_>,
        splices: &mut Vec<Splice>,
    ) -> Result<(), CodecError> {
        let csv_at = At::Member(at, "intGridCsv");
        if def.kind != LayerKind::IntGrid {
            return Err(csv_at.error(ErrorKind::NotEditable));
        }
        if ruled {
            return Err(csv_at.error(ErrorKind::AutoRules));
        }
        let cells = layer.edited.int_grid.as_slice();
        let expected = u64::from(grid.columns) * u64::from(grid.rows);
        if cells.len() as u64 != expected {
            return Err(csv_at.error(ErrorKind::WrongLength { expected }));
        }
        let mut values: Vec<i64> = def.int_grid_values.iter().map(|v| v.value).collect();
        values.sort_unstable();
        let mut items = list_for(cells.len());
        for (index, &value) in cells.iter().enumerate() {
            if value != 0 && values.binary_search(&value).is_err() {
                return Err(At::Item(&csv_at, index).error(ErrorKind::NoSuchIntGridValue { value }));
            }
            items.push(value.to_string());
        }
        let list = layer.node.require("intGridCsv", at)?;
        let text = list_text(layer.file.text, list, &items, Layout::OneLine);
        splices.push(Splice::new(list, text));
        Ok(())
    }

    /// Adds the splice of a tile layer's tiles placed by hand. A tile as
    /// read keeps its text, its `d` written again if its layer's cells
    /// across changed; another is checked, and written as LDtk writes one.
    fn tiles_splice(
        &self,
        layer: &Layer<'_, '_>,
        def: &LayerDef,
        grid: Grid,
        at: &At<'_>,
        splices: &mut Vec<Splice>,
    ) -> Result<(), CodecError> {
        let tiles_at = At::Member(at, "gridTiles");
        if def.kind != LayerKind::Tiles {
            return Err(tiles_at.error(ErrorKind::NotEditable));
        }
        let (read, edited) = (layer.read, layer.edited);
        let list = layer.node.require("gridTiles", at)?;
        let mut as_read: BTreeMap<TileKey, VecDeque<usize>> = BTreeMap::new();
        for (index, tile) in read.grid_tiles.iter().enumerate() {
            as_read
                .entry(TileKey::of(tile))
                .or_default()
                .push_back(index);
        }
        let tileset = read.tileset.and_then(|uid| self.project.tileset(uid));
        let mut items = list_for(edited.grid_tiles.len());
        for (index, tile) in edited.grid_tiles.iter().enumerate() {
            let at = At::Item(&tiles_at, index);
            let cell = grid.cell(tile.px, &at)?;
            let found = as_read
                .get_mut(&TileKey::of(tile))
                .and_then(VecDeque::pop_front);
            let text = match found {
                Some(index) => {
                    let node = list.item(index).expect("the reader read the tile there");
                    let d = node.require("d", &at)?;
                    let mut text = node.text(layer.file.text).to_string();
                    if d.value.as_array() != Some(&[Value::Int(cell)][..]) {
                        let splice = Splice::new(d, format!("[{cell}]"));
                        text = spliced(&text, node.span.range.start, vec![splice]);
                    }
                    text
                }
                None => new_tile(tile, tileset, cell, &at)?,
            };
            items.push(text);
        }
        let text = list_text(layer.file.text, list, &items, Layout::Lines);
        splices.push(Splice::new(list, text));
        Ok(())
    }

    /// Adds the splice of an entities layer's entities. An entity as read
    /// keeps its text, with its place and changed fields written again; a
    /// new one is checked against its definition, and written as LDtk
    /// writes one.
    fn entities_splice(
        &self,
        layer: &Layer<'_, '_>,
        def: &LayerDef,
        at: &At<'_>,
        splices: &mut Vec<Splice>,
    ) -> Result<(), CodecError> {
        let entities_at = At::Member(at, "entityInstances");
        if def.kind != LayerKind::Entities {
            return Err(entities_at.error(ErrorKind::NotAnEntityLayer));
        }
        let (read, edited) = (layer.read, layer.edited);
        let list = layer.node.require("entityInstances", at)?;
        let mut as_read: BTreeMap<&str, VecDeque<usize>> = BTreeMap::new();
        for (index, entity) in read.entities.iter().enumerate() {
            as_read.entry(&entity.iid).or_default().push_back(index);
        }
        let mut iids: Option<BTreeSet<&str>> = None;
        let mut items = list_for(edited.entities.len());
        for (index, entity) in edited.entities.iter().enumerate() {
            let at = At::Item(&entities_at, index);
            let found = as_read
                .get_mut(entity.iid.as_str())
                .and_then(VecDeque::pop_front);
            let text = match found {
                Some(index) => {
                    let node = list.item(index).expect("the reader read the entity there");
                    self.entity_text(layer, node, &read.entities[index], entity, &at)?
                }
                None => {
                    let known = iids.get_or_insert_with(|| layer.file.iids());
                    if !known.insert(&entity.iid) {
                        return Err(At::Member(&at, "iid").error(ErrorKind::DuplicateIid {
                            iid: entity.iid.clone(),
                        }));
                    }
                    self.new_entity_text(read, layer.level, entity, &at)?
                }
            };
            items.push(text);
        }
        let text = list_text(layer.file.text, list, &items, Layout::Lines);
        splices.push(Splice::new(list, text));
        Ok(())
    }

    /// The text of an entity as read, at `node`, with its edits.
    fn entity_text(
        &self,
        layer: &Layer<'_, '_>,
        node: Node<'_>,
        read: &EntityInstance,
        edited: &EntityInstance,
        at: &At<'_>,
    ) -> Result<String, CodecError> {
        let unchanged = [
            (read.identifier == edited.identifier, "__identifier"),
            (read.entity_def == edited.entity_def, "defUid"),
            (read.pivot == edited.pivot, "__pivot"),
            (read.width == edited.width, "width"),
            (read.height == edited.height, "height"),
            (same_fields(&read.fields, &edited.fields), "fieldInstances"),
        ];
        not_edited(&unchanged, at)?;
        let mut splices = Vec::new();
        if read.px != edited.px {
            let def = &self.project.entities[self.entity_index(read.entity_def, at)?];
            splices.push(Splice::new(node.require("px", at)?, point(edited.px)));
            let cell = self.cell(layer.read, def, edited.px, at)?;
            splices.push(Splice::new(node.require("__grid", at)?, point(cell)));
            for (name, axis) in [("__worldX", 0), ("__worldY", 1)] {
                if let Some(member) = node.member(name) {
                    let place = world_place(edited.px[axis], layer.level.world[axis], at)?;
                    splices.push(Splice::new(member, place.to_string()));
                }
            }
        }
        let changed: Vec<(usize, &FieldInstance)> = read
            .fields
            .iter()
            .zip(&edited.fields)
            .enumerate()
            .filter(|(_, (read, edited))| read.value != edited.value)
            .map(|(index, (_, edited))| (index, edited))
            .collect();
        if !changed.is_empty() {
            let def = RawEntityDef::of(self, self.entity_index(read.entity_def, at)?)?;
            let fields_at = At::Member(at, "fieldInstances");
            let list = node.require("fieldInstances", at)?;
            for (index, field) in changed {
                let at = At::Item(&fields_at, index);
                let field_node = list.item(index).expect("the reader read the field there");
                let uid = field_node
                    .require("defUid", &at)?
                    .value
                    .as_i64()
                    .ok_or_else(|| {
                        At::Member(&at, "defUid").error(ErrorKind::WrongType {
                            expected: "a whole number",
                        })
                    })?;
                let field_def = def
                    .fields
                    .iter()
                    .find(|field_def| field_def.uid == uid)
                    .ok_or_else(|| {
                        At::Member(&at, "defUid").error(ErrorKind::NoSuchField { uid })
                    })?;
                let (value, editor) = field_def.texts(self, &field.value, &at)?;
                splices.push(Splice::new(field_node.require("__value", &at)?, value));
                splices.push(Splice::new(
                    field_node.require("realEditorValues", &at)?,
                    editor,
                ));
            }
        }
        Ok(spliced(
            node.text(layer.file.text),
            node.span.range.start,
            splices,
        ))
    }

    /// The text of a new entity, checked against what [`Writer::entity`]
    /// makes of its definition.
    fn new_entity_text(
        &self,
        layer: &LayerInstance,
        level: &Level,
        entity: &EntityInstance,
        at: &At<'_>,
    ) -> Result<String, CodecError> {
        let index = self.entity_index(entity.entity_def, at)?;
        let made = self.entity(layer, entity.entity_def, &entity.iid, entity.px)?;
        let unchanged = [
            (made.identifier == entity.identifier, "__identifier"),
            (made.pivot == entity.pivot, "__pivot"),
            (made.width == entity.width, "width"),
            (made.height == entity.height, "height"),
            (same_fields(&made.fields, &entity.fields), "fieldInstances"),
        ];
        not_edited(&unchanged, at)?;
        let def = RawEntityDef::of(self, index)?;
        let mut fields = list_for(def.fields.len());
        let fields_at = At::Member(at, "fieldInstances");
        for (index, (field_def, field)) in def.fields.iter().zip(&entity.fields).enumerate() {
            let at = At::Item(&fields_at, index);
            let unset = field_def.unset()?;
            let (value, editor) = if field.value == unset {
                (json::to_string_compact(&unset), "[]".to_string())
            } else {
                field_def.texts(self, &field.value, &at)?
            };
            fields.push(format!(
                "{{ \"__identifier\": {}, \"__type\": {}, \"__value\": {value}, \"__tile\": null, \
                 \"defUid\": {}, \"realEditorValues\": {editor} }}",
                string(field_def.identifier),
                string(field_def.kind),
                field_def.uid,
            ));
        }
        let mut members = vec![
            ("__identifier", string(&made.identifier)),
            ("__grid", point(made.cell)),
            ("__pivot", def.pivot.clone()),
            ("__tags", def.tags.clone()),
            ("__tile", def.tile.clone()),
            ("__smartColor", def.color.clone()),
            ("iid", string(&entity.iid)),
            ("width", made.width.to_string()),
            ("height", made.height.to_string()),
            ("defUid", made.entity_def.to_string()),
            ("px", point(entity.px)),
            ("fieldInstances", format!("[{}]", fields.join(", "))),
        ];
        if self.world_places {
            for (name, axis) in [("__worldX", 0), ("__worldY", 1)] {
                let place = world_place(entity.px[axis], level.world[axis], at)?;
                members.push((name, place.to_string()));
            }
        }
        Ok(object(&members))
    }
}

/// Fails with [`ErrorKind::NotEditable`], at the member of the first check
/// that is false.
fn not_edited(checks: &[(bool, &'static str)], at: &At<'_>) -> Result<(), CodecError> {
    match checks.iter().find(|(same, _)| !same) {
        Some((_, name)) => Err(At::Member(at, name).error(ErrorKind::NotEditable)),
        None => Ok(()),
    }
}

/// Whether two lists of fields name the same fields, of the same types, in
/// the same order, whatever their values.
fn same_fields(read: &[FieldInstance], edited: &[FieldInstance]) -> bool {
    read.len() == edited.len()
        && read
            .iter()
            .zip(edited)
            .all(|(read, edited)| read.identifier == edited.identifier && read.kind == edited.kind)
}

/// Adds the splices of a level's size, `pxWid` and `pxHei`, at `node`.
fn size_splices(
    node: Node<'_>,
    level: &Level,
    at: &At<'_>,
    splices: &mut Vec<Splice>,
) -> Result<(), CodecError> {
    for (side, name) in [(level.width, "pxWid"), (level.height, "pxHei")] {
        if side == 0 {
            return Err(At::Member(at, name).error(ErrorKind::OutOfRange {
                min: 1,
                max: i64::from(u32::MAX),
            }));
        }
        splices.push(Splice::new(node.require(name, at)?, side.to_string()));
    }
    Ok(())
}

/// The cells across and down LDtk gives `layer` in a level of `size`:
/// the size less the layer's own offset, over its definition's cell size,
/// rounded up. A layer offset by a cell or more, which LDtk would move when
/// the level is resized, is refused.
fn cells_at(
    size: [u32; 2],
    layer: &LayerInstance,
    def: &LayerDef,
    at: &At<'_>,
) -> Result<[u32; 2], CodecError> {
    let grid = i64::from(def.grid_size);
    let mut cells = [0; 2];
    for (axis, name) in [(0, "pxOffsetX"), (1, "pxOffsetY")] {
        let offset = i64::from(layer.own_offset[axis]);
        if offset.abs() >= grid {
            return Err(At::Member(at, name).error(ErrorKind::NotEditable));
        }
        let pixels = i64::from(size[axis]) - offset;
        let count = if pixels <= 0 {
            0
        } else {
            (pixels + grid - 1) / grid
        };
        cells[axis] = u32::try_from(count).expect("a count of at most a u32's pixels");
    }
    Ok(cells)
}

/// A place in the world: an entity's in its level, plus the level's.
fn world_place(place: i32, level: i64, at: &At<'_>) -> Result<i64, CodecError> {
    level.checked_add(i64::from(place)).ok_or_else(|| {
        At::Member(at, "px").error(ErrorKind::OutOfRange {
            min: i64::MIN,
            max: i64::MAX,
        })
    })
}

/// A layer's cells, for its tiles' places.
#[derive(Clone, Copy)]
struct Grid {
    /// A cell's side in pixels: 1 or more.
    size: u32,
    columns: u32,
    rows: u32,
}

impl Grid {
    /// The index of the cell whose top-left corner is `px`, as LDtk writes
    /// a tile's `d`: across, then down.
    fn cell(self, px: [i32; 2], at: &At<'_>) -> Result<i64, CodecError> {
        let size = i64::from(self.size);
        let axis = |place: i32, count: u32| {
            let place = i64::from(place);
            (place >= 0 && place % size == 0 && place / size < i64::from(count))
                .then_some(place / size)
        };
        match (axis(px[0], self.columns), axis(px[1], self.rows)) {
            (Some(x), Some(y)) => Ok(x + y * i64::from(self.columns)),
            _ => Err(At::Member(at, "px").error(ErrorKind::OffGrid)),
        }
    }
}

/// A tile, by all it holds, to find it among those as read.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct TileKey {
    tile: u32,
    px: [i32; 2],
    src: [i32; 2],
    flip: u8,
    alpha: u32,
}

impl TileKey {
    fn of(tile: &TileInstance) -> Self {
        Self {
            tile: tile.tile,
            px: tile.px,
            src: tile.src,
            flip: tile.flip,
            alpha: tile.alpha.to_bits(),
        }
    }
}

/// A new tile's text, checked, as LDtk writes a tile placed by hand.
fn new_tile(
    tile: &TileInstance,
    tileset: Option<&TilesetDef>,
    cell: i64,
    at: &At<'_>,
) -> Result<String, CodecError> {
    let Some(tileset) = tileset else {
        return Err(at.error(ErrorKind::TilesWithoutTileset));
    };
    let Some(expected) = tileset.tile_source(tile.tile) else {
        return Err(At::Member(at, "t").error(ErrorKind::NoSuchTile { tile: tile.tile }));
    };
    if tile.flip > 3 {
        return Err(At::Member(at, "f").error(ErrorKind::OutOfRange { min: 0, max: 3 }));
    }
    if tile.alpha != 1.0 {
        return Err(At::Member(at, "a").error(ErrorKind::NotOpaque));
    }
    if tile.src != expected {
        return Err(At::Member(at, "src").error(ErrorKind::WrongSource { expected }));
    }
    Ok(format!(
        "{{ \"px\": {}, \"src\": {}, \"f\": {}, \"t\": {}, \"d\": [{cell}], \"a\": 1 }}",
        point(tile.px),
        point(tile.src),
        tile.flip,
        tile.tile,
    ))
}

/// The file a level is written into: its text, its JSON, and, for a level
/// file, its project's JSON, whose iids a new entity's may not take.
struct File<'a> {
    text: &'a str,
    root: Node<'a>,
    project_iids: Option<Node<'a>>,
}

impl<'a> File<'a> {
    /// Every `iid` of the file and of its project: the strings of the
    /// members of that name in their JSON.
    fn iids(&self) -> BTreeSet<&'a str> {
        let mut iids = BTreeSet::new();
        let mut stack: Vec<&Value> = vec![self.root.value];
        stack.extend(self.project_iids.map(|project| project.value));
        while let Some(value) = stack.pop() {
            match value {
                Value::Array(items) => stack.extend(items),
                Value::Object(members) => {
                    for (key, value) in members {
                        match (key.as_str(), value) {
                            ("iid", Value::String(iid)) => {
                                iids.insert(iid.as_str());
                            }
                            _ => stack.push(value),
                        }
                    }
                }
                _ => {}
            }
        }
        iids
    }
}

/// A layer being written: where it is, as read, and as edited.
struct Layer<'f, 'a> {
    file: &'f File<'a>,
    node: Node<'a>,
    read: &'f LayerInstance,
    edited: &'f LayerInstance,
    /// The edited level the layer is in.
    level: &'f Level,
    /// Whether the level's size changed.
    resized: bool,
}

/// A value of a file, and where it is in the file's text.
#[derive(Clone, Copy)]
struct Node<'a> {
    value: &'a Value,
    span: &'a Span,
}

impl<'a> Node<'a> {
    /// The object's member `name`, if it has one.
    fn member(self, name: &str) -> Option<Node<'a>> {
        let members = self.value.as_object()?;
        let index = members.iter().position(|(key, _)| key == name)?;
        Some(Node {
            value: &members.get(index)?.1,
            span: self.span.items.get(index)?,
        })
    }

    /// The object's member `name`, which must be there.
    fn require(self, name: &'static str, at: &At<'_>) -> Result<Node<'a>, CodecError> {
        self.member(name)
            .ok_or_else(|| at.error(ErrorKind::MissingMember { name }))
    }

    /// The array's item at `index`, if it has one.
    fn item(self, index: usize) -> Option<Node<'a>> {
        Some(Node {
            value: self.value.as_array()?.get(index)?,
            span: self.span.items.get(index)?,
        })
    }

    /// Its text in `text`, the file's.
    fn text(self, text: &str) -> &str {
        text.get(self.span.range.clone())
            .expect("a span of the file's text, on character boundaries")
    }
}

/// A value's text in a file, replaced.
struct Splice {
    range: Range<usize>,
    text: String,
}

impl Splice {
    fn new(node: Node<'_>, text: String) -> Self {
        Self {
            range: node.span.range.clone(),
            text,
        }
    }
}

/// `text`, which is at `base` in its file, with each splice's range, in
/// the file, replaced by its text. The splices are inside `text` and apart.
fn spliced(text: &str, base: usize, mut splices: Vec<Splice>) -> String {
    splices.sort_unstable_by_key(|splice| splice.range.start);
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    for splice in splices {
        let start = splice.range.start - base;
        out.push_str(
            text.get(from..start)
                .expect("splices inside the text, apart, on character boundaries"),
        );
        out.push_str(&splice.text);
        from = splice.range.end - base;
    }
    out.push_str(text.get(from..).expect("a splice ends inside the text"));
    out
}

/// How a list written into an empty one lays out its items.
#[derive(Clone, Copy)]
enum Layout {
    /// All on its line, with no space: `[1,0,2]`, as LDtk writes an
    /// IntGrid's cells.
    OneLine,
    /// One a line, a tab further in than the member's line, as LDtk writes
    /// tiles and entities.
    Lines,
}

/// The text of the list at `node` with `items` in place of its own: laid
/// out as its own items are, or by `layout` when it had none.
fn list_text(text: &str, node: Node<'_>, items: &[String], layout: Layout) -> String {
    if items.is_empty() {
        return "[]".to_string();
    }
    let range = node.span.range.clone();
    let between = |from: usize, to: usize| {
        text.get(from..to)
            .expect("spans inside their list, on character boundaries")
            .to_string()
    };
    let (lead, separator, tail) = match node.span.items.as_slice() {
        [] => match layout {
            Layout::OneLine => (String::new(), ",".to_string(), String::new()),
            Layout::Lines => {
                let indent = line_indent(text, range.start);
                (
                    format!("\n{indent}\t"),
                    format!(",\n{indent}\t"),
                    format!("\n{indent}"),
                )
            }
        },
        [only] => {
            let lead = between(range.start + 1, only.range.start);
            let separator = format!(",{lead}");
            (lead, separator, between(only.range.end, range.end - 1))
        }
        [first, second, ..] => {
            let last = node.span.items.last().expect("two items or more");
            (
                between(range.start + 1, first.range.start),
                between(first.range.end, second.range.start),
                between(last.range.end, range.end - 1),
            )
        }
    };
    let mut out = String::with_capacity(
        items
            .iter()
            .map(|item| item.len() + separator.len())
            .sum::<usize>()
            + 2,
    );
    out.push('[');
    out.push_str(&lead);
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(&separator);
        }
        out.push_str(item);
    }
    out.push_str(&tail);
    out.push(']');
    out
}

/// The tabs and spaces that start the line `at` is on.
fn line_indent(text: &str, at: usize) -> &str {
    let before = text.get(..at).unwrap_or(text);
    let line = before.rfind('\n').map_or(0, |newline| newline + 1);
    let rest = text.get(line..).unwrap_or_default();
    let width = rest
        .bytes()
        .take_while(|&byte| byte == b'\t' || byte == b' ')
        .count();
    rest.get(..width).unwrap_or_default()
}

/// Two whole numbers as LDtk writes a point: `[x,y]`.
fn point([x, y]: [i32; 2]) -> String {
    format!("[{x},{y}]")
}

/// A string as JSON.
fn string(text: &str) -> String {
    json::to_string_compact(&Value::String(text.to_string()))
}

/// An object of `members`, each written as given, as LDtk writes an
/// object on one line: `{ "a": 1, "b": 2 }`.
fn object(members: &[(&str, String)]) -> String {
    let members: Vec<String> = members
        .iter()
        .map(|(name, value)| format!("{}: {value}", string(name)))
        .collect();
    format!("{{ {} }}", members.join(", "))
}

/// Whether a string is written as it is in LDtk's editor values: no
/// backslash, quote or control character, which LDtk escapes its own way.
fn plain(text: &str) -> bool {
    !text
        .chars()
        .any(|character| character == '\\' || character == '"' || character.is_control())
}

/// What the writer reads of an entity definition, for a new entity and for
/// field values.
struct RawEntityDef<'a> {
    /// `[pivotX,pivotY]`, their text as read.
    pivot: String,
    /// `tags`, compact, or `[]`.
    tags: String,
    /// `tileRect`, compact, or `null`.
    tile: String,
    /// `color`, compact.
    color: String,
    fields: Vec<RawFieldDef<'a>>,
}

impl<'a> RawEntityDef<'a> {
    fn of(writer: &'a Writer, index: usize) -> Result<Self, CodecError> {
        let root = At::Root;
        let defs_at = At::Member(&root, "defs");
        let entities_at = At::Member(&defs_at, "entities");
        let at = At::Item(&entities_at, index);
        let node = writer
            .raw_entity_def(index)
            .expect("the reader read the definition there");
        let text = writer.text.as_str();
        let pivot = format!(
            "[{},{}]",
            node.require("pivotX", &at)?.text(text),
            node.require("pivotY", &at)?.text(text)
        );
        let compact = |name: &str, missing: &str| {
            node.member(name).map_or(missing.to_string(), |member| {
                json::to_string_compact(member.value)
            })
        };
        let color = node.require("color", &at)?;
        if color.value.as_str().is_none() {
            return Err(At::Member(&at, "color").error(ErrorKind::WrongType {
                expected: "a string",
            }));
        }
        let fields_at = At::Member(&at, "fieldDefs");
        let list = node.require("fieldDefs", &at)?;
        let items = list
            .value
            .as_array()
            .ok_or_else(|| fields_at.error(ErrorKind::WrongType { expected: "a list" }))?;
        let mut fields = list_for(items.len());
        for index in 0..items.len() {
            let field = list.item(index).expect("an item of the list");
            fields.push(RawFieldDef::of(field.value, &At::Item(&fields_at, index))?);
        }
        Ok(Self {
            pivot,
            tags: compact("tags", "[]"),
            tile: compact("tileRect", "null"),
            color: json::to_string_compact(color.value),
            fields,
        })
    }
}

/// What the writer reads of a field definition (`fieldDefs[]`).
struct RawFieldDef<'a> {
    /// Where it is, for errors about its default.
    at: String,
    uid: i64,
    identifier: &'a str,
    /// Its type, as LDtk names it (`__type`).
    kind: &'a str,
    can_be_null: bool,
    is_array: bool,
    /// Its default (`defaultOverride`), as LDtk writes it.
    default: Option<&'a Value>,
}

impl<'a> RawFieldDef<'a> {
    fn of(value: &'a Value, at: &At<'_>) -> Result<Self, CodecError> {
        let members = super::Object::of(value, at)?;
        let text = |name: &'static str| {
            members.require(name)?.as_str().ok_or_else(|| {
                At::Member(at, name).error(ErrorKind::WrongType {
                    expected: "a string",
                })
            })
        };
        Ok(Self {
            at: at.to_string(),
            uid: members.whole("uid", i64::MIN, i64::MAX)?,
            identifier: text("identifier")?,
            kind: text("__type")?,
            can_be_null: members.boolean("canBeNull")?,
            is_array: match members.get("isArray") {
                None => false,
                Some(_) => members.boolean("isArray")?,
            },
            default: members
                .get("defaultOverride")
                .filter(|value| !value.is_null()),
        })
    }

    /// The name of its enum, for a field of a local or external enum.
    fn enum_name(&self) -> Option<(&'static str, &'a str)> {
        if let Some(name) = self.kind.strip_prefix("LocalEnum.") {
            Some(("enums", name))
        } else {
            self.kind
                .strip_prefix("ExternEnum.")
                .map(|name| ("externalEnums", name))
        }
    }

    /// Fails unless the writer writes values of its type.
    fn supported(&self) -> Result<(), ErrorKind> {
        let scalar = matches!(
            self.kind,
            "Int" | "Float" | "Bool" | "String" | "Multilines" | "FilePath"
        ) || self.enum_name().is_some();
        if scalar && !self.is_array {
            Ok(())
        } else {
            Err(ErrorKind::UnsupportedField {
                kind: self.kind.to_string(),
            })
        }
    }

    /// The value LDtk exports for the field when it is not set: its
    /// default, or else `null` when it may be null, or else its type's
    /// zero. A file path is `null` whatever its default.
    fn unset(&self) -> Result<Value, CodecError> {
        let error = |kind: ErrorKind| CodecError::Ldtk {
            at: format!("{}.defaultOverride", self.at),
            kind,
        };
        self.supported().map_err(|kind| CodecError::Ldtk {
            at: self.at.clone(),
            kind,
        })?;
        let zero = |value: Value| if self.can_be_null { Value::Null } else { value };
        let Some(default) = self.default else {
            return Ok(match self.kind {
                "Int" => zero(Value::Int(0)),
                "Float" => zero(Value::Float(0.0)),
                "Bool" => zero(Value::Bool(false)),
                "String" | "Multilines" => zero(Value::String(String::new())),
                // A file path, or an enum.
                _ => Value::Null,
            });
        };
        let wrong = || {
            error(ErrorKind::WrongType {
                expected: "a value of the field's type, as LDtk writes one",
            })
        };
        let (id, param) = wrapped(default).ok_or_else(wrong)?;
        let textual = matches!(self.kind, "String" | "Multilines") || self.enum_name().is_some();
        match (self.kind, id, param) {
            // LDtk gives a file path no default.
            ("FilePath", _, _) => Ok(Value::Null),
            ("Int", "V_Int", Value::Int(number)) if i32::try_from(*number).is_ok() => {
                Ok(Value::Int(*number))
            }
            ("Float", "V_Float", Value::Int(_) | Value::Float(_)) => {
                Ok(Value::Float(param.as_f64().ok_or_else(wrong)?))
            }
            ("Bool", "V_Bool", Value::Bool(value)) => Ok(Value::Bool(*value)),
            (_, "V_String", Value::String(text)) if textual => {
                if plain(text) {
                    Ok(Value::String(text.clone()))
                } else {
                    Err(error(ErrorKind::EscapedString))
                }
            }
            _ => Err(wrong()),
        }
    }

    /// `value`'s texts for the field: its `__value`, and its
    /// `realEditorValues`, which LDtk reads.
    fn texts(
        &self,
        writer: &Writer,
        value: &Value,
        at: &At<'_>,
    ) -> Result<(String, String), CodecError> {
        let value_at = At::Member(at, "__value");
        self.supported().map_err(|kind| value_at.error(kind))?;
        if value.is_null() {
            return if self.can_be_null {
                Ok(("null".to_string(), "[null]".to_string()))
            } else {
                Err(value_at.error(ErrorKind::NotNullable))
            };
        }
        let wrong = |expected: &'static str| value_at.error(ErrorKind::WrongType { expected });
        let id = match (self.kind, value) {
            ("Int", Value::Int(number)) => {
                if i32::try_from(*number).is_err() {
                    return Err(value_at.error(ErrorKind::OutOfRange {
                        min: i64::from(i32::MIN),
                        max: i64::from(i32::MAX),
                    }));
                }
                "V_Int"
            }
            ("Int", _) => return Err(wrong("a whole number")),
            ("Float", Value::Float(number)) if number.is_finite() => "V_Float",
            ("Float", _) => return Err(wrong("a finite float")),
            ("Bool", Value::Bool(_)) => "V_Bool",
            ("Bool", _) => return Err(wrong("true or false")),
            (_, Value::String(text)) => {
                if !plain(text) {
                    return Err(value_at.error(ErrorKind::EscapedString));
                }
                if let Some((list, name)) = self.enum_name()
                    && !writer.enum_has(list, name, text)
                {
                    return Err(value_at.error(ErrorKind::UnknownValue {
                        found: text.clone(),
                    }));
                }
                "V_String"
            }
            (_, _) => return Err(wrong("a string")),
        };
        let text = json::to_string_compact(value);
        let editor = format!("[{{ \"id\": \"{id}\", \"params\": [{text}] }}]");
        Ok((text, editor))
    }
}

/// A value as LDtk writes its editor values: `{"id": "V_Int", "params":
/// [3]}`, its constructor and its one parameter.
fn wrapped(value: &Value) -> Option<(&str, &Value)> {
    let id = value.get("id")?.as_str()?;
    match value.get("params")?.as_array()? {
        [param] => Some((id, param)),
        _ => None,
    }
}

impl Writer {
    /// Whether the enum `name`, of the project's `list` (`enums` or
    /// `externalEnums`), has the value `id`.
    fn enum_has(&self, list: &str, name: &str, id: &str) -> bool {
        let enums = self
            .value
            .get("defs")
            .and_then(|defs| defs.get(list))
            .and_then(Value::as_array)
            .unwrap_or_default();
        enums
            .iter()
            .filter(|known| known.get("identifier").and_then(Value::as_str) == Some(name))
            .filter_map(|known| known.get("values").and_then(Value::as_array))
            .flatten()
            .any(|value| value.get("id").and_then(Value::as_str) == Some(id))
    }
}
