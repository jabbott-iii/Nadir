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

//! The level editor's tests: its edits, undo and redo, the writer's
//! refusals, and saving, on copies of nadir-codec's LDtk fixtures in
//! folders of their own.

use std::fs;
use std::path::{Path, PathBuf};

use nadir_codec::json::{self, Value};
use nadir_codec::{Limits, kbj};
use nadir_core::{Rect, Vec2};

use super::canvas::ZOOMS;
use super::*;

/// The writer's fixture: the level Cave, 64 × 48, of the layers Entities,
/// Walls (an IntGrid of 4 × 3), Ground and Decor (tiles).
const WRITER: &str = include_str!("../../../../crates/codec/tests/ldtk/writer.ldtk");
/// The same project, its level saved apart.
const APART: &str = include_str!("../../../../crates/codec/tests/ldtk/writer_apart.ldtk");
const APART_LEVEL: &str =
    include_str!("../../../../crates/codec/tests/ldtk/writer_apart/0000-Cave.ldtkl");
/// The reader's fixture: the level Field, with an IntGrid that LDtk's rules
/// tile and an auto-layer.
const RULED: &str = include_str!("../../../../crates/codec/tests/ldtk/project.ldtk");

const CAVE: &str = "8e1b2c30-0190-11ef-0af0-000000064af0";
const FIELD: &str = "8e1b2c30-0064-11ef-02bc-0000000192bc";
const HERO: &str = "8e1b2c30-0191-11ef-0af7-000000064ef7";
const MARKER: &str = "8e1b2c30-0192-11ef-0afe-0000000652fe";

const ENTITIES: usize = 0;
const WALLS: usize = 1;
const GROUND: usize = 2;
const DECOR: usize = 3;

/// A fresh `assets` folder for the test `name`, holding `files`, each at
/// its path below it.
fn assets(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root =
        std::env::temp_dir().join(format!("nadir-studio-levels-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in files {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, text).expect("the file");
    }
    root
}

/// The writer's fixture as `levels/cave.ldtk` in a folder of its own, and
/// its level open.
fn cave(name: &str) -> (PathBuf, Editor) {
    let root = assets(name, &[("levels/cave.ldtk", WRITER)]);
    let editor = Editor::open(&root, "levels/cave.ldtk", CAVE).expect("the level opens");
    (root, editor)
}

/// The layer of index `index` of the level as edited.
fn layer(editor: &Editor, index: usize) -> &LayerInstance {
    &editor.layers()[index]
}

/// A press at `from` in the level, held over each of `through`, then let
/// go: one stroke.
fn stroke(editor: &mut Editor, from: Vec2, through: &[Vec2]) {
    editor.follow_pointer(true, from, from);
    for &at in through {
        editor.follow_pointer(true, at, at);
    }
    editor.follow_pointer(false, from, from);
}

/// The middle of the cell `[column, row]` of a grid of 16.
fn middle(column: u32, row: u32) -> Vec2 {
    Vec2::new(column as f32 * 16.0 + 8.0, row as f32 * 16.0 + 8.0)
}

/// The value of the field `field` of the entity `iid`.
fn field(editor: &Editor, iid: &str, field: &str) -> Value {
    editor
        .layers()
        .iter()
        .flat_map(|layer| &layer.entities)
        .find(|entity| entity.iid == iid)
        .and_then(|entity| entity.fields.iter().find(|each| each.identifier == field))
        .map(|each| each.value.clone())
        .unwrap_or_else(|| panic!("no field `{field}` of `{iid}`"))
}

/// The index of the field `name` of the Hero.
fn hero_field(editor: &Editor, name: &str) -> usize {
    layer(editor, ENTITIES).entities[0]
        .fields
        .iter()
        .position(|field| field.identifier == name)
        .expect("the field")
}

#[test]
fn a_level_opens_on_its_top_layer_s_first_tool() {
    let (root, editor) = cave("open");
    let names: Vec<&str> = editor
        .layers()
        .iter()
        .map(|layer| layer.identifier.as_str())
        .collect();
    assert_eq!(names, ["Entities", "Walls", "Ground", "Decor"]);
    assert_eq!(editor.level.identifier, "Cave");
    assert_eq!(editor.level_path, None);
    assert_eq!(editor.layer, ENTITIES);
    assert_eq!(editor.tool, Tool::Select);
    assert_eq!(editor.definition, Some(20));
    assert_eq!(editor.hidden, [false; 4]);
    assert_eq!(editor.history(), (0, 0));
    assert!(!editor.is_dirty());
    assert_eq!(editor.message, None);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_level_that_cannot_be_read_does_not_open() {
    let root = assets(
        "unread",
        &[
            ("levels/cave.ldtk", WRITER),
            ("levels/bad.ldtk", "{"),
            ("levels/far.ldtk", &APART.replace("writer_apart/", "../../")),
            (
                "levels/up.ldtk",
                &APART.replace("writer_apart/", "../levels/writer_apart/"),
            ),
        ],
    );
    let open = |path: &str, iid: &str| Editor::open(&root, path, iid).err();
    assert_eq!(
        open("levels/cave.ldtk", "nope"),
        Some("`levels/cave.ldtk` has no level `nope` now".to_string())
    );
    let missing = open("levels/missing.ldtk", CAVE).expect("an error");
    assert!(
        missing.starts_with("`levels/missing.ldtk` cannot be read: "),
        "{missing}"
    );
    let bad = open("levels/bad.ldtk", CAVE).expect("an error");
    assert!(
        bad.starts_with("`levels/bad.ldtk` cannot be read: "),
        "{bad}"
    );
    // Out of the assets, and back in through `..`: both refused.
    assert_eq!(
        open("levels/far.ldtk", CAVE),
        Some(
            "its level file `../../0000-Cave.ldtkl` is not below the project's folder".to_string()
        )
    );
    assert_eq!(
        open("levels/up.ldtk", CAVE),
        Some(
            "its level file `../levels/writer_apart/0000-Cave.ldtkl` is not below the project's \
             folder"
                .to_string()
        )
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_level_saved_apart_is_read_from_its_level_file() {
    let root = assets(
        "apart",
        &[
            ("levels/apart.ldtk", APART),
            ("levels/writer_apart/0000-Cave.ldtkl", APART_LEVEL),
        ],
    );
    let editor = Editor::open(&root, "levels/apart.ldtk", CAVE).expect("the level opens");
    assert_eq!(
        editor.level_path.as_deref(),
        Some("levels/writer_apart/0000-Cave.ldtkl")
    );
    assert_eq!(editor.layers().len(), 4);
    assert_eq!(
        layer(&editor, WALLS).int_grid,
        [1, 1, 1, 1, 1, 0, 2, 1, 1, 0, 0, 1]
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_layer_of_ldtk_s_rules_is_not_edited() {
    let root = assets("ruled", &[("levels/field.ldtk", RULED)]);
    let editor = Editor::open(&root, "levels/field.ldtk", FIELD).expect("the level opens");
    let editable: Vec<Editable> = editor.layers().iter().map(Editable::of).collect();
    let ruled = Editable::No("LDtk's rules make its tiles");
    assert_eq!(
        editable,
        [Editable::Entities, ruled, ruled, Editable::Tiles]
    );
    assert_eq!(ruled.tools(), [Tool::Pan]);
    assert_eq!(
        Editable::Entities.tools(),
        [Tool::Select, Tool::Place, Tool::Pan]
    );
    assert_eq!(
        Editable::Cells.tools(),
        [Tool::Paint, Tool::Erase, Tool::Fill, Tool::Pick, Tool::Pan]
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn picking_a_layer_keeps_a_tool_of_its_own_and_its_values() {
    let (root, mut editor) = cave("pick-layer");
    editor.pick_layer(WALLS);
    assert_eq!(
        (editor.layer, editor.tool, editor.value),
        (WALLS, Tool::Paint, 1)
    );
    editor.tool = Tool::Fill;
    editor.value = 2;
    editor.tile = Some(4);
    editor.pick_layer(GROUND);
    // Fill is a tool of tiles too; a value is kept for the next IntGrid.
    assert_eq!(
        (editor.layer, editor.tool, editor.tile),
        (GROUND, Tool::Fill, None)
    );
    editor.tile = Some(4);
    editor.pick_layer(GROUND);
    assert_eq!(editor.tile, Some(4));
    editor.pick_layer(ENTITIES);
    assert_eq!(editor.tool, Tool::Select);
    editor.pick_layer(99);
    assert_eq!(editor.layer, ENTITIES);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_stroke_is_one_edit_that_undo_and_redo_step_through() {
    let (root, mut editor) = cave("stroke");
    let before = editor.level.clone();
    editor.pick_layer(WALLS);
    editor.value = 2;
    editor.follow_pointer(true, middle(0, 1), Vec2::ZERO);
    // Dragged two cells in a frame: the cell between is painted too.
    editor.follow_pointer(true, middle(2, 1), Vec2::ZERO);
    assert!(editor.is_dirty());
    assert_eq!(editor.history(), (0, 0));
    editor.follow_pointer(false, middle(2, 1), Vec2::ZERO);
    let painted = [1, 1, 1, 1, 2, 2, 2, 1, 1, 0, 0, 1];
    assert_eq!(layer(&editor, WALLS).int_grid, painted);
    assert_eq!(editor.history(), (1, 0));
    editor.undo();
    assert_eq!(editor.level, before);
    assert_eq!(editor.history(), (0, 1));
    assert!(!editor.is_dirty());
    editor.redo();
    assert_eq!(layer(&editor, WALLS).int_grid, painted);
    assert_eq!(editor.history(), (1, 0));
    // Erasing: a new edit, which forgets what was undone.
    editor.undo();
    editor.tool = Tool::Erase;
    stroke(&mut editor, middle(0, 0), &[]);
    assert_eq!(
        layer(&editor, WALLS).int_grid,
        [0, 1, 1, 1, 1, 0, 2, 1, 1, 0, 0, 1]
    );
    assert_eq!(editor.history(), (1, 0));
    // A press off the layer's cells changes nothing.
    stroke(&mut editor, Vec2::new(-4.0, 70.0), &[]);
    assert_eq!(editor.history(), (1, 0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn fill_and_pick_act_on_the_press() {
    let (root, mut editor) = cave("fill");
    editor.pick_layer(WALLS);
    editor.tool = Tool::Fill;
    editor.value = 2;
    editor.follow_pointer(true, middle(1, 1), Vec2::ZERO);
    assert_eq!(
        layer(&editor, WALLS).int_grid,
        [1, 1, 1, 1, 1, 2, 2, 1, 1, 2, 2, 1]
    );
    assert_eq!(editor.history(), (1, 0));
    editor.follow_pointer(false, middle(1, 1), Vec2::ZERO);
    assert_eq!(editor.history(), (1, 0));
    editor.tool = Tool::Pick;
    stroke(&mut editor, middle(0, 0), &[]);
    assert_eq!((editor.value, editor.tool), (1, Tool::Paint));
    // An empty cell picks nothing.
    editor.undo();
    editor.tool = Tool::Pick;
    stroke(&mut editor, middle(1, 1), &[]);
    assert_eq!((editor.value, editor.tool), (1, Tool::Pick));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn tiles_are_painted_erased_filled_and_picked() {
    let (root, mut editor) = cave("tiles");
    editor.pick_layer(GROUND);
    stroke(&mut editor, middle(1, 1), &[]);
    assert_eq!(
        editor.message,
        Message::error("Pick a tile to paint first.")
    );
    assert_eq!(editor.history(), (0, 0));
    editor.tile = Some(5);
    stroke(&mut editor, middle(1, 1), &[]);
    let at = |editor: &Editor, column, row| edit::tile_at(layer(editor, GROUND), [column, row]);
    assert_eq!(at(&editor, 1, 1), Some(5));
    let flips: Vec<u8> = layer(&editor, GROUND)
        .grid_tiles
        .iter()
        .filter(|tile| tile.px == [16, 16])
        .map(|tile| tile.flip)
        .collect();
    assert_eq!(flips, [0]);
    editor.tool = Tool::Erase;
    stroke(&mut editor, middle(0, 0), &[]);
    assert_eq!(at(&editor, 0, 0), None);
    editor.tool = Tool::Pick;
    stroke(&mut editor, middle(3, 2), &[]);
    assert_eq!((editor.tile, editor.tool), (Some(20), Tool::Paint));
    editor.tool = Tool::Fill;
    stroke(&mut editor, middle(0, 1), &[]);
    // The empty cells joined to the one pressed.
    assert_eq!(at(&editor, 0, 0), Some(20));
    assert_eq!(at(&editor, 2, 2), Some(20));
    assert_eq!(at(&editor, 1, 1), Some(5));
    assert_eq!(editor.history(), (3, 0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_edit_the_writer_refuses_is_taken_back() {
    let (root, mut editor) = cave("refused");
    editor.select(Some(HERO.to_string()));
    let before = editor.level.clone();
    let name = hero_field(&editor, "Name");
    assert!(!editor.set_field(name, Value::String("Ada \"the\" hero".to_string())));
    assert_eq!(editor.level, before);
    assert_eq!(editor.history(), (0, 0));
    let message = editor.message.clone().expect("a message");
    assert!(message.error);
    assert!(
        message.text.starts_with("The edit is refused: "),
        "{}",
        message.text
    );
    // The same value again is no edit.
    let health = hero_field(&editor, "Health");
    assert!(!editor.set_field(health, Value::Int(5)));
    assert!(editor.set_field(health, Value::Int(6)));
    assert_eq!(editor.message, None);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn undo_keeps_the_last_hundred_edits() {
    let (root, mut editor) = cave("bound");
    editor.pick_layer(WALLS);
    for edit in 0..=UNDO {
        editor.value = if edit % 2 == 0 { 2 } else { 1 };
        stroke(&mut editor, middle(0, 0), &[]);
    }
    assert_eq!(editor.history(), (UNDO, 0));
    for _ in 0..UNDO {
        editor.undo();
    }
    // The first edit is past undoing: its value, 2, stays.
    assert_eq!(edit::cell_value(layer(&editor, WALLS), [0, 0]), Some(2));
    assert_eq!(editor.history(), (0, UNDO));
    editor.undo();
    assert_eq!(editor.history(), (0, UNDO));
    for _ in 0..UNDO {
        editor.redo();
    }
    assert_eq!(editor.history(), (UNDO, 0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn typed_fields_are_edited_when_taken() {
    let (root, mut editor) = cave("fields");
    editor.select(Some(HERO.to_string()));
    editor.follow_fields();
    let texts: Vec<&str> = editor.fields.iter().map(String::as_str).collect();
    assert_eq!(texts, ["5", "1.5", "true", "Ada", "", "", "Pine", ""]);
    let (health, speed, kind) = (
        hero_field(&editor, "Health"),
        hero_field(&editor, "Speed"),
        hero_field(&editor, "Kind"),
    );
    editor.fields[health] = "7".to_string();
    editor.fields[speed] = "fast".to_string();
    editor.apply_fields();
    assert_eq!(field(&editor, HERO, "Health"), Value::Int(7));
    // Not a number: not taken; the texts are made again from the values.
    assert_eq!(field(&editor, HERO, "Speed"), Value::Float(1.5));
    editor.follow_fields();
    assert_eq!(editor.fields[speed], "1.5");
    // Picking another entity takes what was typed first.
    editor.fields[kind] = " Oak ".to_string();
    editor.select(Some(MARKER.to_string()));
    assert_eq!(
        field(&editor, HERO, "Kind"),
        Value::String("Oak".to_string())
    );
    assert_eq!(editor.history(), (2, 0));
    editor.follow_fields();
    assert!(editor.fields.is_empty());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn an_entity_is_placed_picked_moved_and_deleted() {
    let (root, mut editor) = cave("entities");
    editor.definition = Some(21);
    editor.tool = Tool::Place;
    stroke(&mut editor, Vec2::new(40.0, 41.0), &[]);
    let placed = editor
        .selected
        .clone()
        .expect("the entity placed is picked");
    assert_eq!(placed.len(), 36);
    let entity = layer(&editor, ENTITIES).entities.last().expect("an entity");
    assert_eq!(
        (entity.iid.as_str(), entity.px, entity.cell),
        (placed.as_str(), [32, 32], [2, 2])
    );
    assert_eq!(editor.history(), (1, 0));
    // Dragged 20 pixels across: a cell, snapped.
    editor.tool = Tool::Select;
    stroke(&mut editor, Vec2::new(36.0, 36.0), &[Vec2::new(56.0, 37.0)]);
    assert_eq!(editor.selected.as_deref(), Some(placed.as_str()));
    let entity = layer(&editor, ENTITIES).entities.last().expect("an entity");
    assert_eq!((entity.px, entity.cell), ([48, 32], [3, 2]));
    assert_eq!(editor.history(), (2, 0));
    // Not snapped: as far as the pointer.
    editor.snap = false;
    stroke(&mut editor, Vec2::new(52.0, 36.0), &[Vec2::new(49.0, 41.0)]);
    let entity = layer(&editor, ENTITIES).entities.last().expect("an entity");
    assert_eq!((entity.px, entity.cell), ([45, 37], [2, 2]));
    // A press on nothing picks nothing.
    stroke(&mut editor, Vec2::new(63.0, 1.0), &[]);
    assert_eq!(editor.selected, None);
    editor.select(Some(placed.clone()));
    editor.delete_selected();
    assert!(
        layer(&editor, ENTITIES)
            .entities
            .iter()
            .all(|entity| entity.iid != placed)
    );
    assert_eq!(editor.selected, None);
    assert_eq!(editor.history(), (4, 0));
    // Undone, it is back, but not picked.
    editor.undo();
    assert!(
        layer(&editor, ENTITIES)
            .entities
            .iter()
            .any(|entity| entity.iid == placed)
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn placing_needs_a_definition_and_a_layer_of_entities() {
    let (root, mut editor) = cave("place");
    editor.definition = None;
    editor.place(Vec2::new(8.0, 8.0));
    assert_eq!(
        editor.message,
        Message::error("Pick an entity to place first.")
    );
    editor.definition = Some(21);
    editor.layer = WALLS;
    editor.place(Vec2::new(8.0, 8.0));
    let message = editor.message.clone().expect("a message");
    assert!(
        message.text.starts_with("The entity cannot be placed: "),
        "{}",
        message.text
    );
    assert_eq!(editor.history(), (0, 0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_level_is_resized_to_the_size_typed() {
    let (root, mut editor) = cave("resize");
    editor.follow_size();
    assert_eq!(editor.size, ["64", "48"]);
    editor.size = ["80".to_string(), " 32 ".to_string()];
    editor.resize();
    assert_eq!((editor.level.width, editor.level.height), (80, 32));
    assert_eq!(
        layer(&editor, WALLS).int_grid,
        [1, 1, 1, 1, 0, 1, 0, 2, 1, 0]
    );
    assert_eq!(editor.history(), (1, 0));
    editor.follow_size();
    assert_eq!(editor.size, ["80", "32"]);
    for typed in ["0", "-1", "wide", ""] {
        editor.size[0] = typed.to_string();
        editor.resize();
        assert_eq!(
            editor.message,
            Message::error("A size is a whole number of pixels, 1 or more.")
        );
    }
    assert_eq!(editor.history(), (1, 0));
    let root_ruled = assets("resize-ruled", &[("levels/field.ldtk", RULED)]);
    let mut ruled = Editor::open(&root_ruled, "levels/field.ldtk", FIELD).expect("the level opens");
    ruled.size = ["32".to_string(), "32".to_string()];
    ruled.resize();
    let message = ruled.message.clone().expect("a message");
    assert!(
        message.text.starts_with("The level cannot be resized: "),
        "{}",
        message.text
    );
    let _ = fs::remove_dir_all(root);
    let _ = fs::remove_dir_all(root_ruled);
}

#[test]
fn saving_writes_the_edit_into_the_file_and_keeps_undo() {
    let (root, mut editor) = cave("save");
    editor.pick_layer(WALLS);
    editor.value = 2;
    stroke(&mut editor, middle(1, 1), &[]);
    assert_eq!(editor.save(), Ok(()));
    assert_eq!(
        editor.message,
        Message::note("Saved: the cook cooks the level again.")
    );
    assert!(!editor.is_dirty());
    assert_eq!(editor.history(), (1, 0));
    let saved = fs::read_to_string(root.join("levels/cave.ldtk")).expect("the file");
    let changed: Vec<(&str, &str)> = WRITER
        .lines()
        .zip(saved.lines())
        .filter(|(before, after)| before != after)
        .collect();
    assert_eq!(WRITER.lines().count(), saved.lines().count());
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(
        changed[0]
            .0
            .contains("\"intGridCsv\": [1,1,1,1,1,0,2,1,1,0,0,1]")
            && changed[0]
                .1
                .contains("\"intGridCsv\": [1,1,1,1,1,2,2,1,1,0,0,1]"),
        "{changed:?}"
    );
    // LDtk's reader reads it as edited.
    let project = ldtk::parse_project(&saved, Limits::default()).expect("the saved file");
    let walls = &project.levels[0].layers.as_ref().expect("layers")[WALLS];
    assert_eq!(walls.int_grid, [1, 1, 1, 1, 1, 2, 2, 1, 1, 0, 0, 1]);
    // No hidden file is left beside it.
    let names: Vec<String> = fs::read_dir(root.join("levels"))
        .expect("the folder")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["cave.ldtk"]);
    // Undone and saved again: the file as it was.
    editor.undo();
    assert_eq!(editor.save(), Ok(()));
    assert_eq!(
        fs::read_to_string(root.join("levels/cave.ldtk")).expect("the file"),
        WRITER
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_level_saved_apart_is_saved_into_its_level_file() {
    let root = assets(
        "save-apart",
        &[
            ("levels/apart.ldtk", APART),
            ("levels/writer_apart/0000-Cave.ldtkl", APART_LEVEL),
        ],
    );
    let mut editor = Editor::open(&root, "levels/apart.ldtk", CAVE).expect("the level opens");
    editor.pick_layer(WALLS);
    stroke(&mut editor, middle(1, 2), &[]);
    assert_eq!(editor.save(), Ok(()));
    assert_eq!(
        fs::read_to_string(root.join("levels/apart.ldtk")).expect("the project"),
        APART
    );
    let level = fs::read_to_string(root.join("levels/writer_apart/0000-Cave.ldtkl"))
        .expect("the level file");
    assert_ne!(level, APART_LEVEL);
    let project = ldtk::parse_project(APART, Limits::default()).expect("the project");
    let read = ldtk::parse_level(&level, &project, Limits::default()).expect("the level file");
    assert_eq!(
        read.layers.as_ref().expect("layers")[WALLS].int_grid,
        [1, 1, 1, 1, 1, 0, 2, 1, 1, 1, 0, 1]
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_file_changed_on_disk_is_not_saved_over_but_reloaded() {
    let (root, mut editor) = cave("on-disk");
    editor.pick_layer(WALLS);
    stroke(&mut editor, middle(1, 1), &[]);
    let path = root.join("levels/cave.ldtk");
    let elsewhere = format!("{WRITER}\n");
    fs::write(&path, &elsewhere).expect("the file");
    assert!(editor.changed_on_disk());
    let refused = editor.save().expect_err("not saved");
    assert_eq!(
        refused,
        "`levels/cave.ldtk` changed on disk since it was read: reload it to edit it as it is now."
    );
    assert!(editor.stale);
    assert!(editor.is_dirty());
    assert_eq!(fs::read_to_string(&path).expect("the file"), elsewhere);
    assert_eq!(editor.reload(), Ok(()));
    assert!(!editor.stale);
    assert!(!editor.is_dirty());
    assert_eq!(editor.history(), (0, 0));
    assert!(!editor.changed_on_disk());
    // A file gone counts as changed, and reloading says why it cannot.
    fs::remove_file(&path).expect("removed");
    assert!(editor.changed_on_disk());
    let gone = editor.reload().expect_err("not reloaded");
    assert!(
        gone.starts_with("`levels/cave.ldtk` cannot be read: "),
        "{gone}"
    );
    assert_eq!(editor.message, Message::error(gone));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_write_that_fails_leaves_no_hidden_file() {
    let root = assets("write-fails", &[("levels/target/inside.txt", "x")]);
    let target = root.join("levels/target");
    assert!(write_file(&target, "text").is_err());
    assert!(!root.join("levels/.target.studio-save").exists());
    assert_eq!(
        fs::read_to_string(target.join("inside.txt")).expect("kept"),
        "x"
    );
    assert!(write_file(Path::new("/"), "text").is_err());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_path_relative_to_a_file_stays_below_the_root() {
    assert_eq!(
        relative_to("levels/field.ldtk", "../sprites/tiles.png").as_deref(),
        Some("sprites/tiles.png")
    );
    assert_eq!(
        relative_to("levels/field.ldtk", "./field\\0000-Field.ldtkl").as_deref(),
        Some("levels/field/0000-Field.ldtkl")
    );
    assert_eq!(relative_to("field.ldtk", "../tiles.png"), None);
    assert_eq!(relative_to("levels/field.ldtk", ".."), None);
    assert_eq!(relative_to("levels/field.ldtk", "../../x.png"), None);
}

/// A cooked folder holding the prefabs of `files`, each its name and its
/// JSON.
fn cooked(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = assets(name, &[]);
    for (prefab, text) in files {
        let value = json::parse(text, Limits::default()).expect("JSON");
        let bytes = kbj::encode(&value, Limits::default()).expect("KBJ");
        let path = root.join(PrefabLibrary::path(prefab));
        fs::create_dir_all(path.parent().expect("a folder")).expect("the folder");
        fs::write(path, bytes).expect("the file");
    }
    root
}

#[test]
fn a_prefab_is_loaded_with_the_prefabs_it_extends() {
    let root = cooked(
        "prefabs",
        &[
            ("base", r#"{"name": "base", "components": {}}"#),
            (
                "hero",
                r#"{"name": "hero", "extends": "base", "components": {}}"#,
            ),
            ("named", r#"{"name": "other", "components": {}}"#),
            (
                "broken",
                r#"{"name": "broken", "extends": "lost", "components": {}}"#,
            ),
        ],
    );
    let mut library = PrefabLibrary::new();
    assert_eq!(load_prefab(&root, &mut library, "hero"), Ok(()));
    assert!(library.get("hero").is_some());
    assert!(library.get("base").is_some());
    assert_eq!(
        load_prefab(&root, &mut library, "named"),
        Err("`data/prefabs/named.kbj` is the prefab `other`".to_string())
    );
    let lost = load_prefab(&root, &mut library, "broken").expect_err("not loaded");
    assert!(
        lost.starts_with("`data/prefabs/lost.kbj` cannot be read: "),
        "{lost}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn the_camera_fits_the_level_and_zooms_about_a_point() {
    let mut camera = Camera::default();
    // An odd margin: the offset on a whole pixel, rounded down.
    camera.fit(Vec2::new(64.0, 48.0), Vec2::new(101.0, 79.0));
    assert_eq!((camera.zoom, camera.offset), (1.0, Vec2::new(18.0, 15.0)));
    camera.fit(Vec2::new(64.0, 48.0), Vec2::new(400.0, 300.0));
    assert_eq!((camera.zoom, camera.offset), (6.0, Vec2::new(8.0, 6.0)));
    assert!(camera.fitted);
    let canvas = Rect::from_min_size(Vec2::new(100.0, 50.0), Vec2::new(400.0, 300.0));
    let about = Vec2::new(200.0, 150.0);
    let under = camera.to_level(canvas, canvas.min + about);
    camera.zoom_by(1, about);
    assert_eq!(camera.zoom, 8.0);
    let after = camera.to_level(canvas, canvas.min + about);
    assert!((after - under).abs().x < 0.2 && (after - under).abs().y < 0.2);
    assert_eq!(
        camera.to_level(canvas, camera.to_screen(canvas, Vec2::new(10.0, 20.0))),
        Vec2::new(10.0, 20.0)
    );
    camera.zoom_by(100, about);
    assert_eq!(camera.zoom, ZOOMS[ZOOMS.len() - 1]);
    camera.zoom_by(-100, about);
    assert_eq!(camera.zoom, ZOOMS[0]);
    // Too large for any zoom: the least, and a level of no size.
    camera.fit(Vec2::new(10_000.0, 10.0), Vec2::new(400.0, 300.0));
    assert_eq!(camera.zoom, ZOOMS[0]);
    camera.fit(Vec2::ZERO, Vec2::new(400.0, 300.0));
    assert_eq!((camera.zoom, camera.offset), (8.0, Vec2::new(200.0, 150.0)));
}

#[test]
fn the_pan_tool_drags_the_view() {
    let (root, mut editor) = cave("pan");
    editor.tool = Tool::Pan;
    let offset = editor.camera.offset;
    editor.follow_pointer(true, Vec2::ZERO, Vec2::new(10.0, 10.0));
    editor.follow_pointer(true, Vec2::ZERO, Vec2::new(30.0, 15.0));
    editor.follow_pointer(true, Vec2::ZERO, Vec2::new(31.0, 15.0));
    editor.follow_pointer(false, Vec2::ZERO, Vec2::new(31.0, 15.0));
    assert_eq!(editor.camera.offset, offset + Vec2::new(21.0, 5.0));
    assert_eq!(editor.history(), (0, 0));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn a_decor_layer_offset_by_its_definition_is_painted_in_its_own_cells() {
    let (root, mut editor) = cave("offset");
    editor.pick_layer(DECOR);
    editor.tile = Some(3);
    // Decor's grid is 8, offset by (4, -4): the cell (1, 1) is 12 to 20
    // across, 4 to 12 down.
    stroke(&mut editor, Vec2::new(13.0, 5.0), &[]);
    assert_eq!(edit::tile_at(layer(&editor, DECOR), [1, 1]), Some(3));
    let _ = fs::remove_dir_all(root);
}
