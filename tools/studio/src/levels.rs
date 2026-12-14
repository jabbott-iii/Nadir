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

//! The Levels page: the levels of the project's LDtk projects, and the
//! level editor (roadmap M12.3; ADR-0111).
//!
//! The editor keeps the level as nadir-codec's LDtk reader reads it, and
//! writes it back through M12.10's [`Writer`], which replaces in the files
//! only the text of what was edited, so that LDtk still opens them. Each
//! edit is written once, without saving, before it is kept: one the writer
//! refuses (a layer of LDtk's rules, a value its field does not take) is
//! taken back, and the editor says why. A stroke of the pointer, from its
//! press to its release, is one edit, and undo and redo step through them.
//! Saving writes the files through a hidden file beside each, which the
//! cook leaves out, so that the cook the studio runs, which watches the
//! project's assets, never reads half of one, and cooks the level again.
//!
//! - [`edit`]: the edits themselves, on the reader's layers.
//! - [`canvas`]: the level drawn, and the pointer's strokes on it.
//! - [`inspector`]: its layers, tools, tiles and values, the entity picked
//!   and its fields beside its prefab's, the level's size, and the view.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, io};

use nadir::assets::Scope;
use nadir::prelude::{AssetServer, AtlasSprite};
use nadir::scene::PrefabLibrary;
use nadir_codec::json::Value;
use nadir_codec::ldtk::{self, LayerInstance, LayerKind, Level, Writer};
use nadir_codec::{Limits, prefab};
use nadir_core::{Pcg32, Vec2};

use crate::catalog::{AssetKind, Catalog};
use crate::preview::{self, Pages};
use crate::references::read_bounded;

pub(crate) mod canvas;
pub(crate) mod edit;
pub(crate) mod inspector;

pub(crate) use canvas::Camera;
pub(crate) use inspector::Action;

/// The most edits kept to undo; the oldest go first.
pub(crate) const UNDO: usize = 100;

/// A level of an LDtk project, as the side panel lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LevelEntry {
    /// Its identifier in LDtk.
    pub(crate) name: String,
    /// Its instance id, which the editor opens it by.
    pub(crate) iid: String,
}

/// The levels of an LDtk project, or why they cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProjectLevels {
    /// The project's file, below the project's `assets` folder.
    pub(crate) path: String,
    pub(crate) levels: Result<Vec<LevelEntry>, String>,
}

/// The levels of each LDtk project that `catalog` lists, read from their
/// files below `assets`.
pub(crate) fn list(assets: &Path, catalog: &Catalog) -> Vec<ProjectLevels> {
    let limits = Limits::default();
    catalog
        .groups()
        .iter()
        .filter(|(kind, _)| *kind == AssetKind::Project)
        .flat_map(|(_, assets)| assets)
        .map(|asset| {
            let path = asset.path.as_str();
            let levels = preview::read_text(&assets.join(path), limits)
                .map_err(|why| format!("`{path}` {why}"))
                .and_then(|text| {
                    ldtk::parse_project(&text, limits)
                        .map_err(|error| format!("`{path}` cannot be read: {error}"))
                })
                .map(|project| {
                    project
                        .levels
                        .into_iter()
                        .map(|level| LevelEntry {
                            name: level.identifier,
                            iid: level.iid,
                        })
                        .collect()
                });
            ProjectLevels {
                path: path.to_string(),
                levels,
            }
        })
        .collect()
}

/// What a press on the canvas does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    /// Paints the tile or the value picked, along the pointer's path.
    Paint,
    /// Empties the cells along the pointer's path.
    Erase,
    /// Fills the cells joined to the one pressed that hold what it holds.
    Fill,
    /// Picks the tile or the value of the cell pressed, then paints.
    Pick,
    /// Picks the entity pressed, and moves it as it is dragged.
    Select,
    /// Places an entity of the definition picked.
    Place,
    /// Moves the view.
    Pan,
}

impl Tool {
    /// Its name, as its tab shows it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Paint => "Paint",
            Self::Erase => "Erase",
            Self::Fill => "Fill",
            Self::Pick => "Pick",
            Self::Select => "Select",
            Self::Place => "Place",
            Self::Pan => "Pan",
        }
    }
}

/// What the editor does with a layer, by what it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Editable {
    /// Tiles placed by hand.
    Tiles,
    /// An IntGrid's cells.
    Cells,
    Entities,
    /// Nothing: the reason, a few words.
    No(&'static str),
}

impl Editable {
    /// What the editor does with `layer`. A layer of tiles that LDtk's
    /// rules made is LDtk's (ADR-0111). An IntGrid whose definition has
    /// rules, or that rules read, but has no tiles of them yet, is shown
    /// as editable, and the writer refuses its edits, saying so.
    pub(crate) fn of(layer: &LayerInstance) -> Self {
        let ruled = !layer.auto_layer_tiles.is_empty();
        match layer.kind {
            LayerKind::Tiles if !ruled => Self::Tiles,
            LayerKind::IntGrid if !ruled => Self::Cells,
            LayerKind::Entities => Self::Entities,
            LayerKind::Tiles | LayerKind::IntGrid | LayerKind::AutoLayer => {
                Self::No("LDtk's rules make its tiles")
            }
            // A kind of a later LDtk reader, which this studio does not
            // know.
            _ => Self::No("a kind of layer the studio does not edit"),
        }
    }

    /// The tools of a layer of this kind, the first the one it starts with.
    pub(crate) fn tools(self) -> &'static [Tool] {
        match self {
            Self::Tiles | Self::Cells => {
                &[Tool::Paint, Tool::Erase, Tool::Fill, Tool::Pick, Tool::Pan]
            }
            Self::Entities => &[Tool::Select, Tool::Place, Tool::Pan],
            Self::No(_) => &[Tool::Pan],
        }
    }
}

/// A line the editor shows under its buttons: what happened last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) text: String,
    /// Whether it says what went wrong, in red.
    pub(crate) error: bool,
}

impl Message {
    fn error(text: impl Into<String>) -> Option<Self> {
        Some(Self {
            text: text.into(),
            error: true,
        })
    }

    fn note(text: impl Into<String>) -> Option<Self> {
        Some(Self {
            text: text.into(),
            error: false,
        })
    }
}

/// A tile set's image, as the cook packed it into an atlas.
pub(crate) struct TileImage {
    /// Its atlas file, below the cooked folder.
    pub(crate) atlas: String,
    pub(crate) sprite: AtlasSprite,
    pub(crate) pages: Pages,
}

/// What the editor reads besides its files: the cooked images of the tile
/// sets, and the prefabs its entities spawn.
pub(crate) struct Loading<'a> {
    pub(crate) catalog: &'a Catalog,
    pub(crate) server: &'a mut AssetServer,
    /// The project's cooked folder.
    pub(crate) cooked: &'a Path,
}

/// The texts of a level's files, as read or as last written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Texts {
    project: String,
    /// The level file's, for a level saved apart.
    level: Option<String>,
}

/// An entity being dragged: where the press was, in the level, and where
/// the entity was then.
#[derive(Clone, Debug, PartialEq)]
struct Drag {
    iid: String,
    from: Vec2,
    px: [i32; 2],
}

/// What the pointer is doing on the canvas, from its press to its
/// release.
#[derive(Clone, Debug, Default, PartialEq)]
struct Gesture {
    /// The button is held down on the canvas.
    holding: bool,
    /// The cell last painted or erased.
    cell: Option<edit::Cell>,
    /// The pointer when the last frame ended, in UI units, for a pan.
    pointer: Vec2,
    drag: Option<Drag>,
}

/// A level open in the editor: its files, the level as edited, its undo
/// and redo, and what the inspector picked.
pub(crate) struct Editor {
    /// The LDtk project's file, below the project's `assets` folder.
    pub(crate) path: String,
    /// The level's instance id.
    pub(crate) iid: String,
    /// The project's `assets` folder.
    assets: PathBuf,
    /// The level file's path, below `assets`, for a level saved apart.
    pub(crate) level_path: Option<String>,
    texts: Texts,
    writer: Writer,
    /// The level as edited, with its layers.
    pub(crate) level: Level,
    /// The level as its files hold it.
    saved: Level,
    undo: VecDeque<Level>,
    redo: Vec<Level>,
    /// The level before the stroke under way.
    stroke: Option<Level>,
    /// One more each time the level changes but for a stroke under way:
    /// what the inspector's text fields follow.
    revision: u64,
    pub(crate) message: Option<Message>,
    /// Whether a file of the level changed on disk while it had edits not
    /// saved: the inspector offers to reload it.
    pub(crate) stale: bool,
    /// The layer picked, by its index, the top-most first.
    pub(crate) layer: usize,
    pub(crate) tool: Tool,
    /// The layers hidden, by index.
    pub(crate) hidden: Vec<bool>,
    /// The tile picked, of the layer's tile set.
    pub(crate) tile: Option<u32>,
    /// The IntGrid value picked: 1 or more.
    pub(crate) value: i64,
    /// The entity definition picked, by its uid.
    pub(crate) definition: Option<i64>,
    /// The entity picked, by its iid.
    pub(crate) selected: Option<String>,
    /// Whether an entity placed or moved snaps to the grid.
    pub(crate) snap: bool,
    pub(crate) camera: Camera,
    gesture: Gesture,
    /// Where the pointer is in the level, while it is over the canvas.
    pub(crate) hover: Option<Vec2>,
    /// The selected entity's fields as typed, and the entity and revision
    /// they were made for.
    pub(crate) fields: Vec<String>,
    fields_of: Option<(String, u64)>,
    /// The level's size as typed: width and height.
    pub(crate) size: [String; 2],
    size_of: Option<u64>,
    /// The tile sets' images, by their uid, or why each has none.
    pub(crate) images: BTreeMap<i64, Result<TileImage, String>>,
    /// The prefabs the entities spawn, and the prefabs they extend.
    pub(crate) prefabs: PrefabLibrary,
    /// Why a prefab cannot be read, by its name.
    pub(crate) prefab_errors: BTreeMap<String, String>,
    rng: Pcg32,
}

impl Editor {
    /// The level of instance id `iid` of the LDtk project `path`, below
    /// `assets`, read from its files for editing.
    ///
    /// # Errors
    ///
    /// Why it cannot be: a file that cannot be read or is not LDtk's, a
    /// level the project does not have, or a level file outside the
    /// project's folder.
    pub(crate) fn open(assets: &Path, path: &str, iid: &str) -> Result<Self, String> {
        let (texts, writer, level, level_path) = read(assets, path, iid)?;
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        let mut editor = Self {
            path: path.to_string(),
            iid: iid.to_string(),
            assets: assets.to_path_buf(),
            level_path,
            texts,
            writer,
            saved: level.clone(),
            level,
            undo: VecDeque::new(),
            redo: Vec::new(),
            stroke: None,
            revision: 0,
            message: None,
            stale: false,
            layer: 0,
            tool: Tool::Pan,
            hidden: Vec::new(),
            tile: None,
            value: 1,
            definition: None,
            selected: None,
            snap: true,
            camera: Camera::default(),
            gesture: Gesture::default(),
            hover: None,
            fields: Vec::new(),
            fields_of: None,
            size: [String::new(), String::new()],
            size_of: None,
            images: BTreeMap::new(),
            prefabs: PrefabLibrary::new(),
            prefab_errors: BTreeMap::new(),
            rng: Pcg32::new(seed, 0x5eed),
        };
        editor.hidden = editor.layers().iter().map(|layer| !layer.visible).collect();
        editor.definition = editor.writer.project().entities.first().map(|def| def.uid);
        if let Some(first) = editor.layers().first() {
            editor.tool = Editable::of(first).tools()[0];
        }
        editor.pick_layer(0);
        Ok(editor)
    }

    /// The project, as the reader reads it.
    pub(crate) fn project(&self) -> &ldtk::Project {
        self.writer.project()
    }

    /// The level's layers, the top-most first.
    pub(crate) fn layers(&self) -> &[LayerInstance] {
        self.level.layers.as_deref().unwrap_or_default()
    }

    /// Whether the level differs from what its files hold.
    pub(crate) fn is_dirty(&self) -> bool {
        self.stroke.is_some() || self.level != self.saved
    }

    /// How many edits undo and redo can step through.
    pub(crate) fn history(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }

    /// Picks the layer of index `index`: the first of its tools if the tool
    /// picked is not one of them, no tile if it is another layer, and its
    /// first IntGrid value if the value picked is not one of its values.
    pub(crate) fn pick_layer(&mut self, index: usize) {
        let Some(layer) = self.layers().get(index) else {
            return;
        };
        let tools = Editable::of(layer).tools();
        let values: Vec<i64> = self
            .project()
            .layer(layer.layer_def)
            .map(|def| {
                def.int_grid_values
                    .iter()
                    .map(|value| value.value)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(&first) = values.first()
            && !values.contains(&self.value)
        {
            self.value = first;
        }
        if index != self.layer {
            self.tile = None;
        }
        self.layer = index;
        if !tools.contains(&self.tool) {
            self.tool = tools[0];
        }
    }

    /// Picks the entity of `iid`, or none; the fields typed for the one
    /// picked before are edited first.
    pub(crate) fn select(&mut self, iid: Option<String>) {
        if self.selected != iid {
            self.apply_fields();
            self.selected = iid;
        }
    }

    /// The layer and index of the entity picked, if it is in the level.
    pub(crate) fn selected_entity(&self) -> Option<(usize, usize)> {
        let iid = self.selected.as_deref()?;
        self.layers().iter().enumerate().find_map(|(layer, each)| {
            each.entities
                .iter()
                .position(|entity| entity.iid == iid)
                .map(|index| (layer, index))
        })
    }

    /// Starts a stroke: the edits until [`Editor::end_stroke`] are one.
    fn begin_stroke(&mut self) {
        if self.stroke.is_none() {
            self.stroke = Some(self.level.clone());
        }
    }

    /// Ends the stroke under way, keeping its edits if the writer writes
    /// them. The pointer's gesture goes on: an edit it makes next starts
    /// another stroke.
    pub(crate) fn end_stroke(&mut self) {
        if let Some(before) = self.stroke.take() {
            self.commit(before);
        }
    }

    /// Makes `change` to the level as one edit, kept if the writer writes
    /// it; whether it was kept. A stroke under way ends first.
    pub(crate) fn edit(&mut self, change: impl FnOnce(&Writer, &mut Level) -> bool) -> bool {
        self.end_stroke();
        let before = self.level.clone();
        if !change(&self.writer, &mut self.level) {
            self.level = before;
            return false;
        }
        self.commit(before)
    }

    /// Keeps the level as it is now if it differs from `before` and the
    /// writer writes it, with `before` to undo; or else goes back to
    /// `before`, saying why. Whether it was kept.
    fn commit(&mut self, before: Level) -> bool {
        if self.level == before {
            return false;
        }
        match self.writer.write(&self.level, self.texts.level.as_deref()) {
            Ok(_) => {
                if self.undo.len() == UNDO {
                    self.undo.pop_front();
                }
                self.undo.push_back(before);
                self.redo.clear();
                self.changed();
                self.message = None;
                true
            }
            Err(error) => {
                self.level = before;
                self.message = Message::error(format!("The edit is refused: {error}"));
                false
            }
        }
    }

    /// Notes that the level changed: its layers' count, the entity picked,
    /// and what the text fields follow.
    fn changed(&mut self) {
        self.revision += 1;
        let layers = self.layers().len();
        self.hidden.resize(layers, false);
        if self.layer >= layers {
            self.layer = 0;
        }
        if self.selected.is_some() && self.selected_entity().is_none() {
            self.selected = None;
        }
    }

    /// Takes the last edit back.
    pub(crate) fn undo(&mut self) {
        self.end_stroke();
        if let Some(before) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.level, before));
            self.changed();
            self.message = None;
        }
    }

    /// Makes the last edit taken back again.
    pub(crate) fn redo(&mut self) {
        self.end_stroke();
        if let Some(after) = self.redo.pop() {
            // Every level redone was undone first, so the two hold at
            // most `UNDO` levels between them.
            self.undo
                .push_back(std::mem::replace(&mut self.level, after));
            self.changed();
            self.message = None;
        }
    }

    /// Deletes the entity picked.
    pub(crate) fn delete_selected(&mut self) {
        let Some((layer, index)) = self.selected_entity() else {
            return;
        };
        self.edit(|_, level| {
            level
                .layers
                .as_mut()
                .and_then(|layers| layers.get_mut(layer))
                .is_some_and(|layer| {
                    layer.entities.remove(index);
                    true
                })
        });
    }

    /// Places an entity of the definition picked at `at` in the level, in
    /// the layer picked, and picks it.
    pub(crate) fn place(&mut self, at: Vec2) {
        let Some(definition) = self.definition else {
            self.message = Message::error("Pick an entity to place first.");
            return;
        };
        let pivot = self
            .project()
            .entity(definition)
            .map_or([0.0; 2], |def| def.pivot);
        let iid = self.unused_iid();
        let index = self.layer;
        let snap = self.snap;
        let mut refused = None;
        let placed = self.edit(|writer, level| {
            let Some(layer) = level
                .layers
                .as_mut()
                .and_then(|layers| layers.get_mut(index))
            else {
                return false;
            };
            let px = edit::place_at(layer, pivot, at, snap);
            match writer.entity(layer, definition, &iid, px) {
                Ok(entity) => {
                    layer.entities.push(entity);
                    true
                }
                Err(error) => {
                    refused = Some(error.to_string());
                    false
                }
            }
        });
        if let Some(error) = refused {
            self.message = Message::error(format!("The entity cannot be placed: {error}"));
        } else if placed {
            self.selected = Some(iid);
        }
    }

    /// An instance id no entity of the level or the project has.
    fn unused_iid(&mut self) -> String {
        loop {
            let iid = edit::new_iid(&mut self.rng);
            let taken = self.texts.project.contains(&iid)
                || self
                    .texts
                    .level
                    .as_deref()
                    .is_some_and(|text| text.contains(&iid))
                || self
                    .layers()
                    .iter()
                    .any(|layer| layer.entities.iter().any(|entity| entity.iid == iid));
            if !taken {
                return iid;
            }
        }
    }

    /// Sets the value of the field `field` of the entity picked; whether
    /// it was kept.
    pub(crate) fn set_field(&mut self, field: usize, value: Value) -> bool {
        let Some((layer, index)) = self.selected_entity() else {
            return false;
        };
        self.edit(|_, level| {
            let Some(slot) = level
                .layers
                .as_mut()
                .and_then(|layers| layers.get_mut(layer))
                .and_then(|layer| layer.entities.get_mut(index))
                .and_then(|entity| entity.fields.get_mut(field))
            else {
                return false;
            };
            if slot.value == value {
                return false;
            }
            slot.value = value;
            true
        })
    }

    /// The text fields of the entity picked, made again from its values
    /// when it or the level changed.
    pub(crate) fn follow_fields(&mut self) {
        let made_for = self
            .selected
            .as_ref()
            .map(|iid| (iid.clone(), self.revision));
        if made_for == self.fields_of {
            return;
        }
        self.fields.clear();
        if let Some((layer, index)) = self.selected_entity() {
            let entity = &self.layers()[layer].entities[index];
            let texts: Vec<String> = entity
                .fields
                .iter()
                .map(|field| edit::field_text(&field.value))
                .collect();
            self.fields = texts;
        }
        self.fields_of = made_for;
    }

    /// Edits each field of the entity picked whose text was typed but not
    /// yet taken: when another entity is picked, or the editor saves.
    pub(crate) fn apply_fields(&mut self) {
        let Some((layer, index)) = self.selected_entity() else {
            return;
        };
        if self.fields_of.as_ref().map(|(iid, _)| iid) != self.selected.as_ref() {
            return;
        }
        let shown: Vec<(edit::FieldKind, String)> = self.layers()[layer].entities[index]
            .fields
            .iter()
            .map(|field| {
                (
                    edit::field_kind(&field.kind),
                    edit::field_text(&field.value),
                )
            })
            .collect();
        let typed = self.fields.clone();
        for (field, ((kind, shown), text)) in shown.into_iter().zip(&typed).enumerate() {
            if *text != shown
                && let Ok(value) = edit::parse_field(kind, text)
            {
                self.set_field(field, value);
            }
        }
    }

    /// The level's size as typed, made again from the level when it
    /// changed.
    pub(crate) fn follow_size(&mut self) {
        if self.size_of != Some(self.revision) {
            self.size = [self.level.width.to_string(), self.level.height.to_string()];
            self.size_of = Some(self.revision);
        }
    }

    /// Resizes the level to the size typed, as LDtk resizes one.
    pub(crate) fn resize(&mut self) {
        let side = |text: &str| text.trim().parse::<u32>().ok().filter(|&side| side > 0);
        let (Some(width), Some(height)) = (side(&self.size[0]), side(&self.size[1])) else {
            self.message = Message::error("A size is a whole number of pixels, 1 or more.");
            return;
        };
        let mut refused = None;
        self.edit(|writer, level| match writer.resize(level, width, height) {
            Ok(resized) => {
                *level = resized;
                true
            }
            Err(error) => {
                refused = Some(error.to_string());
                false
            }
        });
        if let Some(error) = refused {
            self.message = Message::error(format!("The level cannot be resized: {error}"));
        }
    }

    /// Whether a file of the level changed on disk since the editor read
    /// or wrote it; a file that cannot be read counts as changed.
    pub(crate) fn changed_on_disk(&self) -> bool {
        let limits = Limits::default();
        let differs = |path: &str, kept: &str| {
            preview::read_text(&self.assets.join(path), limits).map_or(true, |text| text != kept)
        };
        differs(&self.path, &self.texts.project)
            || match (&self.level_path, &self.texts.level) {
                (Some(path), Some(kept)) => differs(path, kept),
                _ => false,
            }
    }

    /// Writes the level's edits into its files, unless they changed on disk
    /// since they were read, then reads them again. The fields typed and
    /// not yet taken are edited first.
    ///
    /// # Errors
    ///
    /// Why it was not saved, which the editor says too.
    pub(crate) fn save(&mut self) -> Result<(), String> {
        self.apply_fields();
        self.end_stroke();
        let result = self.write();
        self.message = match &result {
            Ok(()) => Message::note("Saved: the cook cooks the level again."),
            Err(why) => Message::error(why.clone()),
        };
        result
    }

    fn write(&mut self) -> Result<(), String> {
        if self.changed_on_disk() {
            self.stale = true;
            return Err(format!(
                "`{}` changed on disk since it was read: reload it to edit it as it is now.",
                self.level_path.as_deref().unwrap_or(&self.path)
            ));
        }
        let written = self
            .writer
            .write(&self.level, self.texts.level.as_deref())
            .map_err(|error| format!("The level cannot be written: {error}"))?;
        // The level file first: a project whose level file is not written
        // yet still opens.
        if let (Some(path), Some(text)) = (&self.level_path, &written.level_file) {
            write_file(&self.assets.join(path), text)
                .map_err(|error| format!("`{path}` cannot be written: {error}"))?;
        }
        if written.project != self.texts.project {
            write_file(&self.assets.join(&self.path), &written.project)
                .map_err(|error| format!("`{}` cannot be written: {error}", self.path))?;
        }
        self.reread()
    }

    /// Reads the level from its files again, as they are now, keeping what
    /// was picked; the edits not saved are lost, and so are undo and redo,
    /// which were of the files as they were.
    ///
    /// # Errors
    ///
    /// As [`Editor::open`], which the editor says too.
    pub(crate) fn reload(&mut self) -> Result<(), String> {
        self.end_stroke();
        let result = self.reread();
        match &result {
            Ok(()) => {
                // What was undone and redone was of the files as they were.
                self.undo.clear();
                self.redo.clear();
                self.message = None;
            }
            Err(why) => self.message = Message::error(why.clone()),
        }
        result
    }

    /// Reads the files again, and takes the level they hold as saved.
    fn reread(&mut self) -> Result<(), String> {
        let (texts, writer, level, level_path) = read(&self.assets, &self.path, &self.iid)?;
        self.texts = texts;
        self.writer = writer;
        self.level_path = level_path;
        self.saved = level.clone();
        self.level = level;
        self.stale = false;
        self.changed();
        Ok(())
    }

    /// Loads the tile sets' images from the cooked atlases, and the
    /// prefabs the entities spawn from the cooked prefabs, letting go of
    /// those loaded before: when the level opens, and when a run of the
    /// cook ends.
    pub(crate) fn load(&mut self, cx: &mut Loading<'_>) {
        cx.server.unload_scope(Scope::Level);
        self.images.clear();
        let tilesets: Vec<(i64, Option<String>)> = self
            .project()
            .tilesets
            .iter()
            .map(|tileset| (tileset.uid, tileset.rel_path.clone()))
            .collect();
        for (uid, rel_path) in tilesets {
            let image = match rel_path {
                Some(rel_path) => self.image(&rel_path, cx),
                None => Err("it has no image of the project's".to_string()),
            };
            self.images.insert(uid, image);
        }
        self.prefabs = PrefabLibrary::new();
        self.prefab_errors.clear();
        let names: Vec<String> = self
            .project()
            .entities
            .iter()
            .map(|def| edit::snake_case(&def.identifier))
            .collect();
        for name in names {
            if let Err(why) = load_prefab(cx.cooked, &mut self.prefabs, &name) {
                self.prefab_errors.insert(name, why);
            }
        }
    }

    /// The image of the tile set whose image is `rel_path`, relative to the
    /// project's file, from its atlas.
    fn image(&self, rel_path: &str, cx: &mut Loading<'_>) -> Result<TileImage, String> {
        let path = relative_to(&self.path, rel_path)
            .ok_or_else(|| format!("its image `{rel_path}` is outside the assets folder"))?
            .to_ascii_lowercase();
        let asset = cx
            .catalog
            .find(AssetKind::TileSet, &path)
            .or_else(|| cx.catalog.find(AssetKind::Sprite, &path))
            .ok_or_else(|| format!("its image `{path}` is not cooked"))?;
        let job = asset
            .job
            .as_deref()
            .ok_or_else(|| format!("the cook names no job for `{path}`"))?
            .to_ascii_lowercase();
        let atlas = format!("{job}.kbj");
        let (sprite, pages) =
            preview::sprite_of(&atlas, preview::stem(&path), cx.server, Scope::Level)?;
        Ok(TileImage {
            atlas,
            sprite,
            pages,
        })
    }
}

/// The files of the level `iid` of the project `path` below `assets`: their
/// texts, a writer of the project's, the level with its layers, and its
/// level file's path below `assets`, for a level saved apart.
fn read(
    assets: &Path,
    path: &str,
    iid: &str,
) -> Result<(Texts, Writer, Level, Option<String>), String> {
    let limits = Limits::default();
    let project =
        preview::read_text(&assets.join(path), limits).map_err(|why| format!("`{path}` {why}"))?;
    let writer = Writer::new(&project, limits)
        .map_err(|error| format!("`{path}` cannot be read: {error}"))?;
    let level = writer
        .project()
        .levels
        .iter()
        .find(|level| level.iid == iid)
        .cloned()
        .ok_or_else(|| format!("`{path}` has no level `{iid}` now"))?;
    if level.layers.is_some() {
        let texts = Texts {
            project,
            level: None,
        };
        return Ok((texts, writer, level, None));
    }
    let external = level
        .external_path
        .as_deref()
        .ok_or_else(|| format!("`{path}`'s level `{}` has no layers", level.identifier))?;
    let level_path = relative_to(path, external)
        .filter(|_| {
            Path::new(external)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        })
        .ok_or_else(|| format!("its level file `{external}` is not below the project's folder"))?;
    let text = preview::read_text(&assets.join(&level_path), limits)
        .map_err(|why| format!("`{level_path}` {why}"))?;
    let level = ldtk::parse_level(&text, writer.project(), limits)
        .map_err(|error| format!("`{level_path}` cannot be read: {error}"))?;
    let texts = Texts {
        project,
        level: Some(text),
    };
    Ok((texts, writer, level, Some(level_path)))
}

/// `rel_path`, relative to the folder of the file `path`, as a path below
/// the same root, `/` between its parts; `None` if it leaves the root.
pub(crate) fn relative_to(path: &str, rel_path: &str) -> Option<String> {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for part in rel_path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Reads the cooked prefab `name`, and the prefabs it extends, into
/// `library`, unless it holds them.
///
/// # Errors
///
/// Why one cannot be read, naming its file.
fn load_prefab(cooked: &Path, library: &mut PrefabLibrary, name: &str) -> Result<(), String> {
    let mut current = name.to_string();
    while library.get(&current).is_none() {
        let file = PrefabLibrary::path(&current);
        let bytes = read_bounded(&cooked.join(&file), Limits::default().max_decoded_bytes)
            .map_err(|error| format!("`{file}` cannot be read: {error}"))?;
        let prefab = prefab::parse(&bytes, Limits::default())
            .map_err(|error| format!("`{file}` cannot be read: {error}"))?;
        if prefab.name != current {
            return Err(format!("`{file}` is the prefab `{}`", prefab.name));
        }
        let base = prefab.extends.clone();
        library.insert(file, prefab);
        match base {
            Some(base) => current = base,
            None => break,
        }
    }
    Ok(())
}

/// Writes `text` to `path` whole: into a hidden file beside it, which the
/// cook leaves out, then renamed over it, so that no reader sees half of
/// it. A write that fails leaves no hidden file.
fn write_file(path: &Path, text: &str) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file's path"))?;
    let temporary = path.with_file_name(format!(".{}.studio-save", name.to_string_lossy()));
    let result = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        // Best effort: the error says what failed.
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests;
