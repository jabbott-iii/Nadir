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

//! LDtk writer tests (ADR-0111): the vectors of `tests/ldtk/`, among them
//! `writer.ldtk` and `writer_apart.ldtk`, laid out as LDtk lays out its
//! saves, and the sandbox's `assets/levels/field.ldtk`, written back with
//! no edit, with each edit, and with each edit the writer refuses.

use std::fmt::Debug;

use nadir_codec::json::{self, Value};
use nadir_codec::ldtk::{
    self, EntityInstance, ErrorKind, LayerInstance, LayerKind, Level, TileInstance, Writer,
};
use nadir_codec::{CodecError, Limits};

/// The iids of `writer.ldtk`: its project, its level, its entities, and
/// its layers.
const PROJECT_IID: &str = "8e1b2c30-0003-11ef-0015-000000000c15";
const CAVE_IID: &str = "8e1b2c30-0190-11ef-0af0-000000064af0";
const HERO_IID: &str = "8e1b2c30-0191-11ef-0af7-000000064ef7";
const MARKER_IID: &str = "8e1b2c30-0192-11ef-0afe-0000000652fe";
const DOOR_IID: &str = "8e1b2c30-0193-11ef-0b05-000000065705";
const OTHER_MARKER_IID: &str = "8e1b2c30-0194-11ef-0b0c-000000065b0c";
const ENTITIES_IID: &str = "8e1b2c30-019a-11ef-0b36-000000067336";

/// The definitions of `writer.ldtk`.
const HERO: i64 = 20;
const MARKER: i64 = 21;
const DOOR: i64 = 22;

fn text(name: &str) -> String {
    let path = format!("{}/tests/ldtk/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The sandbox's level, as its project keeps it.
fn field() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/levels/field.ldtk"
    );
    std::fs::read_to_string(path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn writer(text: &str) -> Writer {
    Writer::new(text, Limits::default()).expect("a project the writer opens")
}

/// The project's first level, as read.
fn first(writer: &Writer) -> Level {
    writer.project().levels[0].clone()
}

/// A level kept in its project, written: the project's text.
fn written(writer: &Writer, level: &Level) -> String {
    let written = writer
        .write(level, None)
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(written.level_file, None, "a level kept in its project");
    written.project
}

/// The first level of a project's text, read back.
fn read_back(text: &str) -> Level {
    let project = ldtk::parse_project(text, Limits::default()).expect("a project");
    project.levels[0].clone()
}

fn layer<'l>(level: &'l Level, identifier: &str) -> &'l LayerInstance {
    level
        .layers
        .as_deref()
        .expect("its layers")
        .iter()
        .find(|layer| layer.identifier == identifier)
        .unwrap_or_else(|| panic!("no layer {identifier}"))
}

fn layer_mut<'l>(level: &'l mut Level, identifier: &str) -> &'l mut LayerInstance {
    level
        .layers
        .as_mut()
        .expect("its layers")
        .iter_mut()
        .find(|layer| layer.identifier == identifier)
        .unwrap_or_else(|| panic!("no layer {identifier}"))
}

fn entity<'l>(level: &'l Level, iid: &str) -> &'l EntityInstance {
    layer(level, "Entities")
        .entities
        .iter()
        .find(|entity| entity.iid == iid)
        .unwrap_or_else(|| panic!("no entity {iid}"))
}

fn entity_mut<'l>(level: &'l mut Level, iid: &str) -> &'l mut EntityInstance {
    layer_mut(level, "Entities")
        .entities
        .iter_mut()
        .find(|entity| entity.iid == iid)
        .unwrap_or_else(|| panic!("no entity {iid}"))
}

/// `text` with each `old` replaced by its `new`: each `old` once in it.
fn replaced(text: &str, edits: &[(&str, &str)]) -> String {
    let mut text = text.to_string();
    for (old, new) in edits {
        assert_eq!(text.matches(old).count(), 1, "once in the text: {old}");
        text = text.replacen(old, new, 1);
    }
    text
}

/// Fails unless `written` is `expected`, naming the first line where
/// they differ.
#[track_caller]
fn assert_text(written: &str, expected: &str, context: &str) {
    if written == expected {
        return;
    }
    let lines = written.split('\n').zip(expected.split('\n'));
    let (line, (left, right)) = lines
        .enumerate()
        .find(|(_, (left, right))| left != right)
        .unwrap_or((
            written.lines().count().min(expected.lines().count()),
            ("(the end)", "(the end)"),
        ));
    panic!(
        "{context}: the texts differ first at line {}:\nwritten:  {left:?}\nexpected: {right:?}",
        line + 1
    );
}

/// `count` tabs.
fn tabs(count: usize) -> String {
    "\t".repeat(count)
}

/// The line of `text` that holds `needle`, with its newline.
fn line_of<'t>(text: &'t str, needle: &str) -> &'t str {
    let at = text.find(needle).expect("the needle in the text");
    let start = text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[at..]
        .find('\n')
        .map_or(text.len(), |newline| at + newline + 1);
    &text[start..end]
}

fn json_of(text: &str) -> Value {
    json::parse(text, Limits::default()).expect("JSON")
}

/// The value at `path` in `value`: member names, and list indexes as
/// numbers.
fn at<'v>(value: &'v mut Value, path: &str) -> &'v mut Value {
    path.split('.').fold(value, |value, step| match value {
        Value::Object(members) => {
            &mut members
                .iter_mut()
                .find(|(name, _)| name == step)
                .unwrap_or_else(|| panic!("no member {step}"))
                .1
        }
        Value::Array(items) => &mut items[step.parse::<usize>().expect("an index")],
        other => panic!("{step} of {other:?}"),
    })
}

/// The JSON of the vector `name`, changed by `edit`, as compact text.
fn variant(name: &str, edit: impl FnOnce(&mut Value)) -> String {
    let mut value = json_of(&text(name));
    edit(&mut value);
    json::to_string_compact(&value)
}

fn ints(values: &[i64]) -> Value {
    Value::Array(values.iter().map(|&value| Value::Int(value)).collect())
}

/// The error of a refusal: where, and what.
fn refused<T: Debug>(result: Result<T, CodecError>) -> (String, ErrorKind) {
    match result {
        Err(CodecError::Ldtk { at, kind }) => (at, kind),
        other => panic!("expected an LDtk error, got {other:?}"),
    }
}

/// A field's value set: the entity's iid, the field's index, the value,
/// and each text of the file it replaces, with the text that takes its
/// place.
type FieldCase = (&'static str, usize, Value, Vec<(String, String)>);

/// An edit of a layer, and the member it changes.
type LayerEdit = (Box<dyn FnOnce(&mut LayerInstance)>, &'static str);

/// An edit of an entity, and the member it changes.
type EntityEdit = (Box<dyn Fn(&mut EntityInstance)>, &'static str);

/// An auto-layer rule group, as LDtk keeps one.
fn rule_group() -> Value {
    json::parse(
        r#"{"uid": 70, "name": "rules", "active": true, "rules": []}"#,
        Limits::default(),
    )
    .expect("JSON")
}

#[test]
fn files_written_with_no_edit_are_their_text_byte_for_byte() {
    for (name, text) in [
        ("project.ldtk", text("project.ldtk")),
        ("writer.ldtk", text("writer.ldtk")),
        ("field.ldtk", field()),
    ] {
        let writer = writer(&text);
        assert_eq!(
            writer.project(),
            &ldtk::parse_project(&text, Limits::default()).expect("a project"),
            "{name}: the reader's project"
        );
        assert!(!writer.project().levels.is_empty(), "{name}");
        for level in &writer.project().levels {
            assert_eq!(written(&writer, level), text, "{name}");
        }
    }
    let apart = [
        (
            "external.ldtk",
            &["external/0000-Level_0.ldtkl", "external/0001-Level_1.ldtkl"][..],
        ),
        ("writer_apart.ldtk", &["writer_apart/0000-Cave.ldtkl"][..]),
    ];
    for (name, files) in apart {
        let project = text(name);
        let writer = writer(&project);
        for file in files {
            let file = text(file);
            let level = ldtk::parse_level(&file, writer.project(), Limits::default())
                .expect("a level file");
            let written = writer.write(&level, Some(&file)).expect("written");
            assert_eq!(written.project, project, "{name}");
            assert_eq!(written.level_file, Some(file), "{name}");
        }
    }
}

#[test]
fn intgrid_cells_are_written_in_place_on_one_line() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let mut level = first(&writer);
    let walls = layer_mut(&mut level, "Walls");
    walls.int_grid[0] = 0;
    walls.int_grid[5] = 2;
    let written = written(&writer, &level);
    assert_eq!(
        written,
        replaced(
            &text,
            &[(
                r#""intGridCsv": [1,1,1,1,1,0,2,1,1,0,0,1]"#,
                r#""intGridCsv": [0,1,1,1,1,2,2,1,1,0,0,1]"#,
            )]
        )
    );
    assert_eq!(read_back(&written), level);
}

#[test]
fn the_sandbox_s_collision_is_written_in_place() {
    let text = field();
    let writer = writer(&text);
    let mut level = first(&writer);
    let collision = layer_mut(&mut level, "Collision");
    let csv = |cells: &[i64]| {
        let cells: Vec<String> = cells.iter().map(i64::to_string).collect();
        format!("\"intGridCsv\": [{}]", cells.join(","))
    };
    let before = csv(&collision.int_grid);
    for index in [0, 65, collision.int_grid.len() - 1] {
        collision.int_grid[index] = 1 - collision.int_grid[index];
    }
    let after = csv(&collision.int_grid);
    let written = written(&writer, &level);
    assert_eq!(written, replaced(&text, &[(&before, &after)]));
    assert_eq!(read_back(&written), level);
}

#[test]
fn tiles_placed_by_hand_are_added_and_removed_one_a_line() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let tileset = writer.project().tileset(1).expect("the tile set");
    let mut level = first(&writer);
    let ground = layer_mut(&mut level, "Ground");
    // The tuft over the floor, in its cell.
    let tuft = ground.grid_tiles.remove(1);
    assert_eq!((tuft.tile, tuft.px), (8, [0, 0]));
    let new = TileInstance::new(tileset, 7, [32, 0], 2).expect("a tile of the set");
    assert_eq!(
        (new.tile, new.px, new.src, new.flip, new.alpha),
        (7, [32, 0], [2, 19], 2, 1.0),
        "its corner: the padding, 2, and its row, 1, of 16 and 1 of spacing"
    );
    ground.grid_tiles.push(new);
    let written = written(&writer, &level);
    let last = r#"{ "px": [48,32], "src": [104,36], "f": 0, "t": 20, "d": [11], "a": 1 }"#;
    let added = format!(
        r#"{last},
{}{{ "px": [32,0], "src": [2,19], "f": 2, "t": 7, "d": [2], "a": 1 }}"#,
        tabs(6)
    );
    assert_eq!(
        written,
        replaced(
            &text,
            &[
                (
                    &format!(
                        "{}{}\n",
                        tabs(6),
                        r#"{ "px": [0,0], "src": [19,19], "f": 0, "t": 8, "d": [0], "a": 1 },"#
                    ),
                    "",
                ),
                (last, &added),
            ]
        )
    );
    assert_eq!(read_back(&written), level);
}

#[test]
fn a_list_emptied_is_written_empty_and_one_filled_is_laid_out_a_line_an_item() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let mut level = first(&writer);
    let tiles = std::mem::take(&mut layer_mut(&mut level, "Decor").grid_tiles);
    let emptied = written(&writer, &level);
    let list = format!(
        "\"gridTiles\": [\n{t6}{}\n{t5}]",
        [
            r#"{ "px": [8,0], "src": [19,2], "f": 0, "t": 1, "d": [1], "a": 1 },"#,
            r#"{ "px": [56,48], "src": [36,2], "f": 0, "t": 2, "d": [55], "a": 1 }"#,
        ]
        .join(&format!("\n{}", tabs(6))),
        t6 = tabs(6),
        t5 = tabs(5),
    );
    assert_eq!(emptied, replaced(&text, &[(&list, "\"gridTiles\": []")]));
    assert_eq!(read_back(&emptied), level);

    // Filled again, by a writer of the text written: a tile a line, a tab
    // further in than the list's member.
    let writer = self::writer(&emptied);
    let mut level = first(&writer);
    layer_mut(&mut level, "Decor").grid_tiles = tiles;
    assert_eq!(written(&writer, &level), text);
}

#[test]
fn an_entity_moved_is_written_with_the_cell_and_world_place_ldtk_gives_it() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let mut level = first(&writer);
    let hero = entity_mut(&mut level, HERO_IID);
    hero.px = [40, 17];
    // Not read: the writer writes the cell LDtk gives the place.
    hero.cell = [9, 9];
    let written = written(&writer, &level);
    assert_eq!(
        written,
        replaced(
            &text,
            &[
                (r#""__grid": [1,1],"#, r#""__grid": [2,1],"#),
                (r#""px": [24,32],"#, r#""px": [40,17],"#),
                // The level's place in the world is (256, 128).
                (r#""__worldX": 280,"#, r#""__worldX": 296,"#),
                ("\"__worldY\": 160\n", "\"__worldY\": 145\n"),
            ]
        )
    );
    entity_mut(&mut level, HERO_IID).cell = [2, 1];
    assert_eq!(read_back(&written), level);
}

#[test]
fn an_entity_s_cell_is_its_place_over_the_cell_size_rounded_toward_zero() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    // A marker's pivot is its top-left corner. A door's is its
    // bottom-right corner, whose place counts one less on each axis.
    let cases = [
        (MARKER_IID, [-24, -1], [-1, 0]),
        (MARKER_IID, [-16, -17], [-1, -1]),
        (MARKER_IID, [15, 16], [0, 1]),
        (DOOR_IID, [16, 16], [0, 0]),
        (DOOR_IID, [17, 33], [1, 2]),
        (DOOR_IID, [0, -15], [0, -1]),
    ];
    for (iid, px, cell) in cases {
        let mut level = first(&writer);
        entity_mut(&mut level, iid).px = px;
        let read = read_back(&written(&writer, &level));
        assert_eq!(entity(&read, iid).cell, cell, "{px:?}");
    }
    // A hero's pivot is its bottom middle.
    let level = first(&writer);
    let made = [
        (MARKER, [-24, -1], [-1, 0]),
        (MARKER, [15, 16], [0, 1]),
        (HERO, [-8, 0], [0, 0]),
        (HERO, [8, 16], [0, 0]),
        (HERO, [8, 17], [0, 1]),
    ];
    for (definition, px, cell) in made {
        let entity = writer
            .entity(layer(&level, "Entities"), definition, "new", px)
            .expect("an entity");
        assert_eq!(entity.cell, cell, "{px:?}");
    }
}

#[test]
fn a_new_entity_is_its_definition_s_with_each_field_as_ldtk_leaves_it_unset() {
    let writer = writer(&text("writer.ldtk"));
    let level = first(&writer);
    let entities = layer(&level, "Entities");
    let hero = writer
        .entity(entities, HERO, "new-hero", [40, 16])
        .expect("a hero");
    assert_eq!(
        (hero.identifier.as_str(), hero.iid.as_str(), hero.entity_def),
        ("Hero", "new-hero", HERO)
    );
    assert_eq!(
        (hero.px, hero.cell, hero.pivot, hero.width, hero.height),
        ([40, 16], [2, 0], [0.5, 1.0], 16, 16)
    );
    let fields: Vec<(&str, &str, &Value)> = hero
        .fields
        .iter()
        .map(|field| (field.identifier.as_str(), field.kind.as_str(), &field.value))
        .collect();
    assert_eq!(
        fields,
        [
            // Its default.
            ("Health", "Int", &Value::Int(3)),
            // No default, and it may not be null: its type's zero.
            ("Speed", "Float", &Value::Float(0.0)),
            ("Brave", "Bool", &Value::Bool(true)),
            // No default, and it may be null.
            ("Name", "String", &Value::Null),
            ("Motto", "Multilines", &Value::String(String::new())),
            ("Script", "FilePath", &Value::Null),
            ("Kind", "LocalEnum.Kind", &Value::String("Oak".to_string())),
            ("Mood", "ExternEnum.Mood", &Value::Null),
        ]
    );
    let marker = writer
        .entity(entities, MARKER, "new-marker", [-4, 70])
        .expect("a marker");
    assert_eq!(
        (marker.cell, marker.pivot, marker.width, marker.height),
        ([0, 4], [0.0, 0.0], 8, 8)
    );
    assert!(marker.fields.is_empty());

    // A field that may be null with no default, of the vectors' rock.
    let writer = self::writer(&text("project.ldtk"));
    let level = first(&writer);
    let rock = writer
        .entity(layer(&level, "Entities"), 21, "new-rock", [8, 16])
        .expect("a rock");
    assert_eq!(rock.fields.len(), 1);
    assert_eq!(rock.fields[0].value, Value::Null);
}

#[test]
fn a_new_entity_is_written_on_one_line_as_ldtk_writes_one() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let mut level = first(&writer);
    let entities = layer(&level, "Entities");
    let mut hero = writer
        .entity(entities, HERO, "new-hero", [40, 16])
        .expect("a hero");
    hero.fields[3].value = Value::String("Bob".to_string());
    let marker = writer
        .entity(entities, MARKER, "new-marker", [16, 24])
        .expect("a marker");
    let added = layer_mut(&mut level, "Entities");
    added.entities.push(hero);
    added.entities.push(marker);
    let written = written(&writer, &level);

    let last = concat!(
        r#"{ "__identifier": "Marker", "__grid": [3,2], "__pivot": [0,0], "__tags": [], "#,
        r##""__tile": null, "__smartColor": "#FFCC00", "##,
        r#""iid": "8e1b2c30-0194-11ef-0b0c-000000065b0c", "width": 8, "height": 8, "#,
        r#""defUid": 21, "px": [56,40], "fieldInstances": [], "__worldX": 312, "__worldY": 168 }"#,
    );
    let hero = concat!(
        r#"{ "__identifier": "Hero", "__grid": [2,0], "__pivot": [0.5,1], "#,
        r#""__tags": ["player"], "__tile": {"tilesetUid":1,"x":2,"y":2,"w":16,"h":16}, "#,
        r##""__smartColor": "#E04040", "iid": "new-hero", "width": 16, "height": 16, "##,
        r#""defUid": 20, "px": [40,16], "fieldInstances": ["#,
        r#"{ "__identifier": "Health", "__type": "Int", "__value": 3, "__tile": null, "#,
        r#""defUid": 40, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Speed", "__type": "Float", "__value": 0.0, "__tile": null, "#,
        r#""defUid": 41, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Brave", "__type": "Bool", "__value": true, "__tile": null, "#,
        r#""defUid": 42, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Name", "__type": "String", "__value": "Bob", "__tile": null, "#,
        r#""defUid": 43, "realEditorValues": [{ "id": "V_String", "params": ["Bob"] }] }, "#,
        r#"{ "__identifier": "Motto", "__type": "Multilines", "__value": "", "__tile": null, "#,
        r#""defUid": 44, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Script", "__type": "FilePath", "__value": null, "__tile": null, "#,
        r#""defUid": 45, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Kind", "__type": "LocalEnum.Kind", "__value": "Oak", "#,
        r#""__tile": null, "defUid": 46, "realEditorValues": [] }, "#,
        r#"{ "__identifier": "Mood", "__type": "ExternEnum.Mood", "__value": null, "#,
        r#""__tile": null, "defUid": 47, "realEditorValues": [] }], "#,
        r#""__worldX": 296, "__worldY": 144 }"#,
    );
    let marker = concat!(
        r#"{ "__identifier": "Marker", "__grid": [1,1], "__pivot": [0,0], "__tags": [], "#,
        r##""__tile": null, "__smartColor": "#FFCC00", "iid": "new-marker", "width": 8, "##,
        r#""height": 8, "defUid": 21, "px": [16,24], "fieldInstances": [], "#,
        r#""__worldX": 272, "__worldY": 152 }"#,
    );
    let after = format!("{last},\n{t6}{hero},\n{t6}{marker}", t6 = tabs(6));
    assert_eq!(written, replaced(&text, &[(last, &after)]));
    assert_eq!(read_back(&written), level);
}

#[test]
fn entities_deleted_take_their_text_with_them() {
    let text = text("writer.ldtk");
    let writer = writer(&text);

    let mut level = first(&writer);
    layer_mut(&mut level, "Entities")
        .entities
        .retain(|entity| entity.iid != MARKER_IID);
    let written_once = written(&writer, &level);
    assert_eq!(
        written_once,
        replaced(&text, &[(line_of(&text, MARKER_IID), "")])
    );
    assert_eq!(read_back(&written_once), level);

    // The door's text is on many lines.
    let mut level = first(&writer);
    layer_mut(&mut level, "Entities")
        .entities
        .retain(|entity| entity.iid != DOOR_IID);
    let written_once = written(&writer, &level);
    // From the brace that opens the door to the one that opens the next.
    let door = text.find("\"__identifier\": \"Door\"").expect("the door");
    let door = text[..door].rfind('{').expect("its brace");
    let next = text.find(OTHER_MARKER_IID).expect("the other marker");
    let next = text[..next].rfind('{').expect("its brace");
    assert_eq!(written_once, format!("{}{}", &text[..door], &text[next..]));
    assert_eq!(read_back(&written_once), level);

    let mut level = first(&writer);
    layer_mut(&mut level, "Entities").entities.clear();
    let written_once = written(&writer, &level);
    let read = read_back(&written_once);
    assert_eq!(read, level);
    assert!(written_once.contains("\"entityInstances\": []"));
}

#[test]
fn each_field_value_is_written_into_its_value_and_ldtk_s_editor_values() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    // A field set in the editor keeps its value a line, and its editor
    // values a line further in.
    let editor = |id: &str, param: &str| {
        format!(
            "\"realEditorValues\": [\n{}{{ \"id\": \"{id}\", \"params\": [{param}] }}\n{}]",
            tabs(10),
            tabs(9)
        )
    };
    let set = |id: &str, param: &str| {
        format!("\"realEditorValues\": [{{ \"id\": \"{id}\", \"params\": [{param}] }}]")
    };
    // One not set is on one line.
    let unset = |value: &str, uid: i64| {
        format!(
            "\"__value\": {value}, \"__tile\": null, \"defUid\": {uid}, \"realEditorValues\": []"
        )
    };
    let unset_now = |value: &str, uid: i64, editor: &str| {
        format!("\"__value\": {value}, \"__tile\": null, \"defUid\": {uid}, {editor}")
    };
    let cases: Vec<FieldCase> = vec![
        (
            HERO_IID,
            0,
            Value::Int(7),
            vec![
                ("\"__value\": 5,".into(), "\"__value\": 7,".into()),
                (editor("V_Int", "5"), set("V_Int", "7")),
            ],
        ),
        (
            HERO_IID,
            0,
            Value::Int(i64::from(i32::MIN)),
            vec![
                ("\"__value\": 5,".into(), "\"__value\": -2147483648,".into()),
                (editor("V_Int", "5"), set("V_Int", "-2147483648")),
            ],
        ),
        (
            HERO_IID,
            1,
            Value::Float(2.25),
            vec![
                ("\"__value\": 1.5,".into(), "\"__value\": 2.25,".into()),
                (editor("V_Float", "1.5"), set("V_Float", "2.25")),
            ],
        ),
        (
            HERO_IID,
            1,
            Value::Float(-3.0),
            vec![
                ("\"__value\": 1.5,".into(), "\"__value\": -3.0,".into()),
                (editor("V_Float", "1.5"), set("V_Float", "-3.0")),
            ],
        ),
        (
            HERO_IID,
            2,
            Value::Bool(false),
            vec![(
                unset("true", 42),
                unset_now("false", 42, &set("V_Bool", "false")),
            )],
        ),
        (
            HERO_IID,
            3,
            Value::Null,
            vec![
                ("\"__value\": \"Ada\",".into(), "\"__value\": null,".into()),
                (
                    editor("V_String", "\"Ada\""),
                    "\"realEditorValues\": [null]".into(),
                ),
            ],
        ),
        (
            HERO_IID,
            3,
            Value::String("Ada Lovelace, née Byron".into()),
            vec![
                (
                    "\"__value\": \"Ada\",".into(),
                    "\"__value\": \"Ada Lovelace, née Byron\",".into(),
                ),
                (
                    editor("V_String", "\"Ada\""),
                    set("V_String", "\"Ada Lovelace, née Byron\""),
                ),
            ],
        ),
        (
            HERO_IID,
            4,
            Value::String("Be kind".into()),
            vec![(
                unset("\"\"", 44),
                unset_now("\"Be kind\"", 44, &set("V_String", "\"Be kind\"")),
            )],
        ),
        (
            HERO_IID,
            5,
            Value::String("scripts/hero.lua".into()),
            vec![(
                unset("null", 45),
                unset_now(
                    "\"scripts/hero.lua\"",
                    45,
                    &set("V_String", "\"scripts/hero.lua\""),
                ),
            )],
        ),
        (
            HERO_IID,
            6,
            Value::String("Oak".into()),
            vec![
                (
                    "\"__value\": \"Pine\",".into(),
                    "\"__value\": \"Oak\",".into(),
                ),
                (editor("V_String", "\"Pine\""), set("V_String", "\"Oak\"")),
            ],
        ),
        (
            HERO_IID,
            7,
            Value::String("Angry".into()),
            vec![(
                unset("null", 47),
                unset_now("\"Angry\"", 47, &set("V_String", "\"Angry\"")),
            )],
        ),
        (
            DOOR_IID,
            0,
            Value::Null,
            vec![
                ("\"__value\": true,\n".into(), "\"__value\": null,\n".into()),
                (
                    editor("V_Bool", "true"),
                    "\"realEditorValues\": [null]".into(),
                ),
            ],
        ),
    ];
    for (iid, index, value, edits) in cases {
        let mut level = first(&writer);
        entity_mut(&mut level, iid).fields[index].value = value.clone();
        let written = written(&writer, &level);
        let edits: Vec<(&str, &str)> = edits
            .iter()
            .map(|(old, new)| (old.as_str(), new.as_str()))
            .collect();
        assert_text(
            &written,
            &replaced(&text, &edits),
            &format!("{index}: {value:?}"),
        );
        assert_eq!(read_back(&written), level, "{index}: {value:?}");
    }
}

#[test]
fn edits_of_every_kind_at_once_read_back_as_made() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let tileset = writer.project().tileset(1).expect("the tile set");
    let mut level = first(&writer);
    let hero = entity_mut(&mut level, HERO_IID);
    hero.px = [8, 48];
    hero.cell = [0, 2];
    hero.fields[0].value = Value::Int(-1);
    hero.fields[7].value = Value::String("Calm".to_string());
    let mut made = writer
        .entity(layer(&level, "Entities"), HERO, "new-hero", [64, 48])
        .expect("a hero");
    made.fields[2].value = Value::Bool(false);
    let entities = layer_mut(&mut level, "Entities");
    entities
        .entities
        .retain(|entity| entity.iid != OTHER_MARKER_IID);
    entities.entities.insert(0, made);
    layer_mut(&mut level, "Walls").int_grid = vec![2; 12];
    let decor = layer_mut(&mut level, "Decor");
    decor.grid_tiles.reverse();
    decor
        .grid_tiles
        .push(TileInstance::new(tileset, 20, [0, 0], 1).expect("a tile"));
    let written = written(&writer, &level);
    assert_eq!(read_back(&written), level);
    // And again, by a writer of what was written: the same text.
    let again = self::writer(&written);
    assert_eq!(self::written(&again, &level), written);
}

#[test]
fn a_level_resized_keeps_what_is_inside_from_its_top_left_corner() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let level = first(&writer);
    let resized = writer.resize(&level, 80, 40).expect("resized");
    assert_eq!((resized.width, resized.height), (80, 40));
    let cells: Vec<(&str, u32, u32)> = resized
        .layers
        .iter()
        .flatten()
        .map(|layer| (layer.identifier.as_str(), layer.columns, layer.rows))
        .collect();
    // The decor's cells are of 8, and it is moved 4 right and 4 up:
    // ceil((80 - 4) / 8) by ceil((40 + 4) / 8).
    assert_eq!(
        cells,
        [
            ("Entities", 5, 3),
            ("Walls", 5, 3),
            ("Ground", 5, 3),
            ("Decor", 10, 6)
        ]
    );
    assert_eq!(
        layer(&resized, "Walls").int_grid,
        [1, 1, 1, 1, 0, 1, 0, 2, 1, 0, 1, 0, 0, 1, 0]
    );
    assert_eq!(
        layer(&resized, "Ground").grid_tiles,
        layer(&level, "Ground").grid_tiles
    );
    assert_eq!(
        layer(&resized, "Decor").grid_tiles.as_slice(),
        &layer(&level, "Decor").grid_tiles[..1],
        "the tile 48 down is past its 6 cells of 8"
    );
    let iids: Vec<&str> = layer(&resized, "Entities")
        .entities
        .iter()
        .map(|entity| entity.iid.as_str())
        .collect();
    // The door, 48 down, is out of the level; markers may be out of it.
    assert_eq!(iids, [HERO_IID, MARKER_IID, OTHER_MARKER_IID]);

    let written = written(&writer, &resized);
    let mut expected = json_of(&text);
    let level_at = |path: &str| format!("levels.0.{path}");
    *at(&mut expected, &level_at("pxWid")) = Value::Int(80);
    *at(&mut expected, &level_at("pxHei")) = Value::Int(40);
    for index in 0..3 {
        *at(
            &mut expected,
            &level_at(&format!("layerInstances.{index}.__cWid")),
        ) = Value::Int(5);
    }
    *at(&mut expected, &level_at("layerInstances.3.__cWid")) = Value::Int(10);
    *at(&mut expected, &level_at("layerInstances.3.__cHei")) = Value::Int(6);
    *at(&mut expected, &level_at("layerInstances.1.intGridCsv")) =
        ints(&[1, 1, 1, 1, 0, 1, 0, 2, 1, 0, 1, 0, 0, 1, 0]);
    // A tile's cell counts the cells across, now 5.
    for (index, cell) in [0, 0, 6, 13].into_iter().enumerate() {
        *at(
            &mut expected,
            &level_at(&format!("layerInstances.2.gridTiles.{index}.d")),
        ) = ints(&[cell]);
    }
    let Value::Array(decor) = at(&mut expected, &level_at("layerInstances.3.gridTiles")) else {
        panic!("the decor's tiles");
    };
    decor.remove(1);
    let Value::Array(entities) = at(&mut expected, &level_at("layerInstances.0.entityInstances"))
    else {
        panic!("the entities");
    };
    entities.remove(2);
    assert_eq!(json_of(&written), expected);
    assert_eq!(read_back(&written), resized);
}

#[test]
fn a_level_shrunk_to_one_pixel_keeps_only_its_first_cells() {
    let writer = writer(&text("writer.ldtk"));
    let resized = writer.resize(&first(&writer), 1, 1).expect("resized");
    let cells: Vec<(u32, u32)> = resized
        .layers
        .iter()
        .flatten()
        .map(|layer| (layer.columns, layer.rows))
        .collect();
    // The decor, 4 right, has no cell across: ceil((1 - 4) / 8) is 0.
    assert_eq!(cells, [(1, 1), (1, 1), (1, 1), (0, 1)]);
    assert_eq!(layer(&resized, "Walls").int_grid, [1]);
    let ground: Vec<(u32, [i32; 2])> = layer(&resized, "Ground")
        .grid_tiles
        .iter()
        .map(|tile| (tile.tile, tile.px))
        .collect();
    assert_eq!(ground, [(0, [0, 0]), (8, [0, 0])]);
    assert!(layer(&resized, "Decor").grid_tiles.is_empty());
    let iids: Vec<&str> = layer(&resized, "Entities")
        .entities
        .iter()
        .map(|entity| entity.iid.as_str())
        .collect();
    assert_eq!(iids, [MARKER_IID, OTHER_MARKER_IID]);
    let written = written(&writer, &resized);
    assert_eq!(read_back(&written), resized);
}

#[test]
fn an_intgrid_of_no_cells_given_cells_writes_them_on_one_line() {
    // The walls moved 4 right: a level 1 pixel wide leaves them no cell.
    let text = text("writer.ldtk");
    let walls = line_of(&text, "\"__identifier\": \"Walls\"");
    let moved = walls
        .replace("\"__pxTotalOffsetX\": 0,", "\"__pxTotalOffsetX\": 4,")
        .replace("\"pxOffsetX\": 0,", "\"pxOffsetX\": 4,");
    let text = replaced(&text, &[(walls, &moved)]);
    let writer = writer(&text);
    let narrow = writer.resize(&first(&writer), 1, 48).expect("resized");
    assert_eq!(
        (
            layer(&narrow, "Walls").columns,
            layer(&narrow, "Walls").rows
        ),
        (0, 3)
    );
    let emptied = written(&writer, &narrow);
    assert!(emptied.contains("\"intGridCsv\": [], \"autoLayerTiles\""));

    // Wide again: ceil((64 - 4) / 16) cells across, empty but one.
    let writer = self::writer(&emptied);
    let mut wide = writer.resize(&first(&writer), 64, 48).expect("resized");
    let cells = &mut layer_mut(&mut wide, "Walls").int_grid;
    assert_eq!(cells.len(), 12);
    cells[1] = 2;
    let written = written(&writer, &wide);
    assert!(
        written.contains("\"intGridCsv\": [0,2,0,0,0,0,0,0,0,0,0,0], \"autoLayerTiles\""),
        "as LDtk writes cells: on one line, with no space"
    );
    assert_eq!(read_back(&written), wide);
}

#[test]
fn a_level_saved_apart_resized_writes_its_size_into_its_project_too() {
    let project = text("writer_apart.ldtk");
    let file = text("writer_apart/0000-Cave.ldtkl");
    let writer = writer(&project);
    let level = ldtk::parse_level(&file, writer.project(), Limits::default()).expect("a level");
    let resized = writer.resize(&level, 80, 40).expect("resized");
    let written = writer.write(&resized, Some(&file)).expect("written");
    assert_eq!(
        written.project,
        replaced(
            &project,
            &[(
                r#""pxWid": 64, "pxHei": 48,"#,
                r#""pxWid": 80, "pxHei": 40,"#
            )]
        )
    );
    let level_file = written.level_file.expect("the level file");
    let mut expected = json_of(&file);
    *at(&mut expected, "pxWid") = Value::Int(80);
    *at(&mut expected, "pxHei") = Value::Int(40);
    for index in 0..3 {
        *at(&mut expected, &format!("layerInstances.{index}.__cWid")) = Value::Int(5);
    }
    *at(&mut expected, "layerInstances.3.__cWid") = Value::Int(10);
    *at(&mut expected, "layerInstances.3.__cHei") = Value::Int(6);
    *at(&mut expected, "layerInstances.1.intGridCsv") =
        ints(&[1, 1, 1, 1, 0, 1, 0, 2, 1, 0, 1, 0, 0, 1, 0]);
    for (index, cell) in [0, 0, 6, 13].into_iter().enumerate() {
        *at(
            &mut expected,
            &format!("layerInstances.2.gridTiles.{index}.d"),
        ) = ints(&[cell]);
    }
    let Value::Array(decor) = at(&mut expected, "layerInstances.3.gridTiles") else {
        panic!("the decor's tiles");
    };
    decor.remove(1);
    let Value::Array(entities) = at(&mut expected, "layerInstances.0.entityInstances") else {
        panic!("the entities");
    };
    entities.remove(2);
    assert_eq!(json_of(&level_file), expected);

    let read = ldtk::parse_project(&written.project, Limits::default()).expect("a project");
    assert_eq!(
        (read.levels[0].width, read.levels[0].height),
        (80, 40),
        "the project's size of the level"
    );
    let read_level = ldtk::parse_level(&level_file, &read, Limits::default()).expect("a level");
    assert_eq!(read_level, resized);
}

#[test]
fn entities_of_a_world_laid_out_in_a_line_have_no_place_in_the_world() {
    let project = text("writer_apart.ldtk");
    let file = text("writer_apart/0000-Cave.ldtkl");
    let writer = writer(&project);
    let mut level = ldtk::parse_level(&file, writer.project(), Limits::default()).expect("a level");
    let hero = entity_mut(&mut level, HERO_IID);
    hero.px = [40, 17];
    hero.cell = [2, 1];
    let marker = writer
        .entity(layer(&level, "Entities"), MARKER, "new-marker", [16, 24])
        .expect("a marker");
    layer_mut(&mut level, "Entities").entities.push(marker);
    let written = writer.write(&level, Some(&file)).expect("written");
    assert_eq!(
        written.project, project,
        "the same size: the project as read"
    );
    let last = concat!(
        r#"{ "__identifier": "Marker", "__grid": [3,2], "__pivot": [0,0], "__tags": [], "#,
        r##""__tile": null, "__smartColor": "#FFCC00", "##,
        r#""iid": "8e1b2c30-0194-11ef-0b0c-000000065b0c", "width": 8, "height": 8, "#,
        r#""defUid": 21, "px": [56,40], "fieldInstances": [] }"#,
    );
    let marker = concat!(
        r#"{ "__identifier": "Marker", "__grid": [1,1], "__pivot": [0,0], "__tags": [], "#,
        r##""__tile": null, "__smartColor": "#FFCC00", "iid": "new-marker", "width": 8, "##,
        r#""height": 8, "defUid": 21, "px": [16,24], "fieldInstances": [] }"#,
    );
    let after = format!("{last},\n{}{marker}", tabs(4));
    let level_file = written.level_file.expect("the level file");
    assert_eq!(
        level_file,
        replaced(
            &file,
            &[
                (r#""__grid": [1,1],"#, r#""__grid": [2,1],"#),
                (r#""px": [24,32],"#, r#""px": [40,17],"#),
                (last, &after),
            ]
        )
    );
    let read =
        ldtk::parse_level(&level_file, writer.project(), Limits::default()).expect("a level");
    assert_eq!(read, level);
}

#[test]
fn write_refuses_a_level_whose_files_it_does_not_have() {
    let writer = writer(&text("writer.ldtk"));
    let mut level = first(&writer);
    level.iid = "elsewhere".to_string();
    assert_eq!(
        refused(writer.write(&level, None)),
        (
            "levels".to_string(),
            ErrorKind::NoSuchLevel {
                iid: "elsewhere".to_string()
            }
        )
    );
    let file = text("writer_apart/0000-Cave.ldtkl");
    assert_eq!(
        refused(writer.write(&first(&writer), Some(&file))),
        ("levels[0]".to_string(), ErrorKind::NotSavedApart)
    );

    let writer = self::writer(&text("writer_apart.ldtk"));
    let apart = first(&writer);
    assert_eq!(
        refused(writer.write(&apart, None)),
        ("levels[0]".to_string(), ErrorKind::SavedApart)
    );
    assert!(matches!(
        writer.write(&apart, Some("{ \"iid\": ")),
        Err(CodecError::Json { .. })
    ));
    // Another project's level file is not one of this project's.
    assert_eq!(
        refused(writer.write(&apart, Some(&text("external/0000-Level_0.ldtkl")))),
        (
            "layerInstances[2].__type".to_string(),
            ErrorKind::KindMismatch
        )
    );

    // One level's file given for another's.
    let writer = self::writer(&text("external.ldtk"));
    let file_0 = text("external/0000-Level_0.ldtkl");
    let file_1 = text("external/0001-Level_1.ldtkl");
    let level_0 = ldtk::parse_level(&file_0, writer.project(), Limits::default()).expect("level 0");
    let level_1 = ldtk::parse_level(&file_1, writer.project(), Limits::default()).expect("level 1");
    assert_eq!(
        refused(writer.write(&level_1, Some(&file_0))),
        (
            "iid".to_string(),
            ErrorKind::WrongLevelFile { iid: level_0.iid }
        )
    );
}

/// Checks that `edit`, made to the first level of `writer`'s project,
/// is refused, at `at`, for `kind`.
fn check_refused(writer: &Writer, edit: impl FnOnce(&mut Level), at: &str, kind: ErrorKind) {
    let mut level = first(writer);
    edit(&mut level);
    assert_eq!(
        refused(writer.write(&level, None)),
        (at.to_string(), kind),
        "{at}"
    );
}

#[test]
fn write_refuses_edits_to_what_it_does_not_edit() {
    let writer = writer(&text("writer.ldtk"));
    let not = ErrorKind::NotEditable;
    let level = |member: &str| format!("levels[0].{member}");
    check_refused(
        &writer,
        |l| l.identifier = "Den".into(),
        &level("identifier"),
        not.clone(),
    );
    check_refused(&writer, |l| l.uid = 9, &level("uid"), not.clone());
    check_refused(&writer, |l| l.world[1] = 0, &level("worldX"), not.clone());
    check_refused(
        &writer,
        |l| l.background = [0; 3],
        &level("__bgColor"),
        not.clone(),
    );
    check_refused(
        &writer,
        |l| l.external_path = Some("cave.ldtkl".into()),
        &level("externalRelPath"),
        not.clone(),
    );
    let field = entity(&first(&writer), HERO_IID).fields[0].clone();
    check_refused(
        &writer,
        |l| l.fields.push(field),
        &level("fieldInstances"),
        not.clone(),
    );
    check_refused(
        &writer,
        |l| l.layers = None,
        &level("layerInstances"),
        not.clone(),
    );
    check_refused(
        &writer,
        |l| _ = l.layers.as_mut().expect("its layers").pop(),
        &level("layerInstances"),
        not.clone(),
    );

    let walls = |member: &str| format!("levels[0].layerInstances[1].{member}");
    let edits: Vec<LayerEdit> = vec![
        (Box::new(|l| l.identifier = "Rocks".into()), "__identifier"),
        (Box::new(|l| l.kind = LayerKind::Tiles), "__type"),
        (Box::new(|l| l.layer_def = 12), "layerDefUid"),
        (Box::new(|l| l.grid_size = 8), "__gridSize"),
        (Box::new(|l| l.opacity = 0.5), "__opacity"),
        (Box::new(|l| l.offset = [1, 0]), "__pxTotalOffsetX"),
        (Box::new(|l| l.own_offset = [0, 1]), "pxOffsetX"),
        (Box::new(|l| l.tileset = Some(1)), "__tilesetDefUid"),
        (Box::new(|l| l.visible = false), "visible"),
        (
            Box::new(|l| l.auto_layer_tiles = vec![tile()]),
            "autoLayerTiles",
        ),
        (Box::new(|l| l.columns = 5), "__cWid"),
        (Box::new(|l| l.rows = 4), "__cWid"),
    ];
    for (edit, member) in edits {
        check_refused(
            &writer,
            |l| edit(layer_mut(l, "Walls")),
            &walls(member),
            not.clone(),
        );
    }
    // Ground is a tile layer, entities an entities layer.
    check_refused(
        &writer,
        |l| layer_mut(l, "Ground").int_grid = vec![0; 12],
        "levels[0].layerInstances[2].intGridCsv",
        not.clone(),
    );
    check_refused(
        &writer,
        |l| layer_mut(l, "Walls").grid_tiles.push(tile()),
        &walls("gridTiles"),
        not.clone(),
    );
    let hero = entity(&first(&writer), HERO_IID).clone();
    check_refused(
        &writer,
        |l| layer_mut(l, "Walls").entities.push(hero),
        &walls("entityInstances"),
        ErrorKind::NotAnEntityLayer,
    );
}

/// A tile of `writer.ldtk`'s tile set: its first, at the top-left corner.
fn tile() -> TileInstance {
    let writer = writer(&text("writer.ldtk"));
    let tileset = writer.project().tileset(1).expect("the tile set");
    TileInstance::new(tileset, 0, [0, 0], 0).expect("a tile")
}

#[test]
fn write_refuses_a_size_or_cells_ldtk_would_not_give() {
    let text = text("writer.ldtk");
    let writer = writer(&text);
    let range = ErrorKind::OutOfRange {
        min: 1,
        max: i64::from(u32::MAX),
    };
    check_refused(&writer, |l| l.width = 0, "levels[0].pxWid", range.clone());
    check_refused(&writer, |l| l.height = 0, "levels[0].pxHei", range);
    // Resized, with the layers' cells left as they were.
    check_refused(
        &writer,
        |l| l.width = 80,
        "levels[0].layerInstances[0].__cWid",
        ErrorKind::CellCount {
            columns: 5,
            rows: 3,
        },
    );
    check_refused(
        &writer,
        |l| l.height = 64,
        "levels[0].layerInstances[0].__cWid",
        ErrorKind::CellCount {
            columns: 4,
            rows: 4,
        },
    );
    // Shrunk by hand, with a tile left past the ground's last row.
    check_refused(
        &writer,
        |l| {
            l.height = 32;
            for layer in l.layers.iter_mut().flatten() {
                layer.rows = if layer.identifier == "Decor" { 5 } else { 2 };
            }
            layer_mut(l, "Walls").int_grid.truncate(8);
        },
        "levels[0].layerInstances[2].gridTiles[3].px",
        ErrorKind::OffGrid,
    );
    let csv = "levels[0].layerInstances[1].intGridCsv";
    check_refused(
        &writer,
        |l| layer_mut(l, "Walls").int_grid.push(0),
        csv,
        ErrorKind::WrongLength { expected: 12 },
    );
    for value in [3, -1] {
        check_refused(
            &writer,
            |l| layer_mut(l, "Walls").int_grid[4] = value,
            &format!("{csv}[4]"),
            ErrorKind::NoSuchIntGridValue { value },
        );
    }

    let limits = Limits {
        max_entries: 64,
        ..Limits::default()
    };
    let tight = Writer::new(&text, limits).expect("a project of lists of 64 at most");
    // 4 by 17 cells of 16.
    check_refused(
        &tight,
        |l| l.height = 17 * 16,
        "levels[0].layerInstances[0]",
        ErrorKind::TooManyCells,
    );
    let level = first(&tight);
    assert_eq!(
        refused(tight.resize(&level, 64, 17 * 16)),
        ("layerInstances[0]".to_string(), ErrorKind::TooManyCells)
    );
    // The decor's 8 by 8 cells of 8, of a level 56 down: 64.
    assert!(tight.resize(&level, 64, 56).is_ok());
}

#[test]
fn write_refuses_a_tile_ldtk_would_not_place() {
    let writer = writer(&text("writer.ldtk"));
    let tileset = writer.project().tileset(1).expect("the tile set");
    let new = |edit: &dyn Fn(&mut TileInstance)| {
        let mut tile = TileInstance::new(tileset, 7, [32, 0], 0).expect("a tile");
        edit(&mut tile);
        move |level: &mut Level| layer_mut(level, "Ground").grid_tiles.push(tile)
    };
    let tile_at = |member: &str| format!("levels[0].layerInstances[2].gridTiles[4].{member}");
    check_refused(
        &writer,
        new(&|tile| tile.tile = 21),
        &tile_at("t"),
        ErrorKind::NoSuchTile { tile: 21 },
    );
    check_refused(
        &writer,
        new(&|tile| tile.flip = 4),
        &tile_at("f"),
        ErrorKind::OutOfRange { min: 0, max: 3 },
    );
    check_refused(
        &writer,
        new(&|tile| tile.alpha = 0.5),
        &tile_at("a"),
        ErrorKind::NotOpaque,
    );
    check_refused(
        &writer,
        new(&|tile| tile.src = [0, 0]),
        &tile_at("src"),
        ErrorKind::WrongSource { expected: [2, 19] },
    );
    for px in [[3, 0], [0, 15], [64, 0], [0, 48], [-16, 0], [0, -16]] {
        check_refused(
            &writer,
            new(&|tile| tile.px = px),
            &tile_at("px"),
            ErrorKind::OffGrid,
        );
    }
    // A tile as read, moved off its layer's grid.
    check_refused(
        &writer,
        |level| layer_mut(level, "Ground").grid_tiles[0].px = [1, 0],
        "levels[0].layerInstances[2].gridTiles[0].px",
        ErrorKind::OffGrid,
    );

    // A tile layer of no tile set.
    let text = variant("writer.ldtk", |value| {
        *at(value, "levels.0.layerInstances.2.__tilesetDefUid") = Value::Null;
        *at(value, "levels.0.layerInstances.2.gridTiles") = Value::Array(Vec::new());
    });
    let bare = self::writer(&text);
    check_refused(
        &bare,
        |level| layer_mut(level, "Ground").grid_tiles.push(tile()),
        "levels[0].layerInstances[2].gridTiles[0]",
        ErrorKind::TilesWithoutTileset,
    );
}

#[test]
fn write_refuses_an_entity_ldtk_would_not_place() {
    let writer = writer(&text("writer.ldtk"));
    let made = |definition: i64, iid: &str| {
        writer
            .entity(
                layer(&first(&writer), "Entities"),
                definition,
                iid,
                [16, 16],
            )
            .expect("an entity")
    };
    let entities = "levels[0].layerInstances[0].entityInstances";
    let push = |entity: EntityInstance| {
        move |level: &mut Level| layer_mut(level, "Entities").entities.push(entity)
    };
    let not = ErrorKind::NotEditable;

    let mut unknown = made(MARKER, "new");
    unknown.entity_def = 99;
    check_refused(
        &writer,
        push(unknown),
        &format!("{entities}[4].defUid"),
        ErrorKind::NoSuchEntity { uid: 99 },
    );
    let edits: Vec<EntityEdit> = vec![
        (Box::new(|e| e.identifier = "Hera".into()), "__identifier"),
        (Box::new(|e| e.pivot = [0.5, 0.5]), "__pivot"),
        (Box::new(|e| e.width = 32), "width"),
        (Box::new(|e| e.height = 8), "height"),
        (Box::new(|e| _ = e.fields.pop()), "fieldInstances"),
        (
            Box::new(|e| e.fields[0].kind = "Float".into()),
            "fieldInstances",
        ),
    ];
    for (edit, member) in &edits {
        let mut entity = made(HERO, "new");
        edit(&mut entity);
        check_refused(
            &writer,
            push(entity),
            &format!("{entities}[4].{member}"),
            not.clone(),
        );
    }
    // The same edits, and its definition, of an entity as read.
    for (edit, member) in &edits {
        check_refused(
            &writer,
            |level| edit(entity_mut(level, HERO_IID)),
            &format!("{entities}[0].{member}"),
            not.clone(),
        );
    }
    check_refused(
        &writer,
        |level| entity_mut(level, HERO_IID).entity_def = MARKER,
        &format!("{entities}[0].defUid"),
        not.clone(),
    );

    // An iid of the file's, or of another new entity's.
    for iid in [
        PROJECT_IID,
        CAVE_IID,
        ENTITIES_IID,
        HERO_IID,
        OTHER_MARKER_IID,
    ] {
        check_refused(
            &writer,
            push(made(MARKER, iid)),
            &format!("{entities}[4].iid"),
            ErrorKind::DuplicateIid {
                iid: iid.to_string(),
            },
        );
    }
    let twin = made(MARKER, "twin");
    check_refused(
        &writer,
        |level| {
            let layer = layer_mut(level, "Entities");
            layer.entities.push(twin.clone());
            layer.entities.push(twin);
        },
        &format!("{entities}[5].iid"),
        ErrorKind::DuplicateIid {
            iid: "twin".to_string(),
        },
    );

    // A level saved apart: its project's iids are taken too.
    let project = text("writer_apart.ldtk");
    let file = text("writer_apart/0000-Cave.ldtkl");
    let apart = self::writer(&project);
    let mut level = ldtk::parse_level(&file, apart.project(), Limits::default()).expect("a level");
    let entity = apart
        .entity(layer(&level, "Entities"), MARKER, PROJECT_IID, [0, 0])
        .expect("a marker");
    layer_mut(&mut level, "Entities").entities.push(entity);
    assert_eq!(
        refused(apart.write(&level, Some(&file))),
        (
            "layerInstances[0].entityInstances[4].iid".to_string(),
            ErrorKind::DuplicateIid {
                iid: PROJECT_IID.to_string()
            }
        )
    );
}

#[test]
fn write_refuses_a_field_value_ldtk_would_not_take() {
    let writer = writer(&text("writer.ldtk"));
    let value_at = |entity: usize, field: usize| {
        format!(
            "levels[0].layerInstances[0].entityInstances[{entity}].fieldInstances[{field}].__value"
        )
    };
    let wrong = |expected: &'static str| ErrorKind::WrongType { expected };
    let int_range = ErrorKind::OutOfRange {
        min: i64::from(i32::MIN),
        max: i64::from(i32::MAX),
    };
    let cases = [
        (0, Value::String("5".into()), wrong("a whole number")),
        (0, Value::Float(5.0), wrong("a whole number")),
        (0, Value::Int(i64::from(i32::MAX) + 1), int_range.clone()),
        (0, Value::Int(i64::from(i32::MIN) - 1), int_range),
        (0, Value::Null, ErrorKind::NotNullable),
        (1, Value::Int(2), wrong("a finite float")),
        (1, Value::Float(f64::NAN), wrong("a finite float")),
        (1, Value::Float(f64::INFINITY), wrong("a finite float")),
        (2, Value::Int(1), wrong("true or false")),
        (2, Value::Null, ErrorKind::NotNullable),
        (3, Value::Int(1), wrong("a string")),
        (3, Value::Bool(true), wrong("a string")),
        (
            3,
            Value::String("say \"hi\"".into()),
            ErrorKind::EscapedString,
        ),
        (
            3,
            Value::String("C:\\maps".into()),
            ErrorKind::EscapedString,
        ),
        (
            4,
            Value::String("two\nlines".into()),
            ErrorKind::EscapedString,
        ),
        (4, Value::String("a\ttab".into()), ErrorKind::EscapedString),
        (5, Value::Array(Vec::new()), wrong("a string")),
        (
            6,
            Value::String("Birch".into()),
            ErrorKind::UnknownValue {
                found: "Birch".into(),
            },
        ),
        (6, Value::Null, ErrorKind::NotNullable),
        // Oak is a kind, not a mood.
        (
            7,
            Value::String("Oak".into()),
            ErrorKind::UnknownValue {
                found: "Oak".into(),
            },
        ),
    ];
    for (field, value, kind) in cases {
        check_refused(
            &writer,
            |level| entity_mut(level, HERO_IID).fields[field].value = value.clone(),
            &value_at(0, field),
            kind,
        );
    }
    check_refused(
        &writer,
        |level| {
            entity_mut(level, DOOR_IID).fields[1].value =
                Value::Array(vec![Value::String("Iron".into())]);
        },
        &value_at(2, 1),
        ErrorKind::UnsupportedField {
            kind: "Array<String>".into(),
        },
    );

    // A field of a definition the entity's does not have.
    let text = variant("writer.ldtk", |value| {
        *at(
            value,
            "levels.0.layerInstances.0.entityInstances.0.fieldInstances.0.defUid",
        ) = Value::Int(98);
    });
    check_refused(
        &self::writer(&text),
        |level| entity_mut(level, HERO_IID).fields[0].value = Value::Int(4),
        "levels[0].layerInstances[0].entityInstances[0].fieldInstances[0].defUid",
        ErrorKind::NoSuchField { uid: 98 },
    );

    // The vectors' tree has a color.
    let writer = self::writer(&self::text("project.ldtk"));
    check_refused(
        &writer,
        |level| {
            layer_mut(level, "Entities").entities[0].fields[5].value =
                Value::String("#FFFFFF".into());
        },
        &value_at(0, 5),
        ErrorKind::UnsupportedField {
            kind: "Color".into(),
        },
    );
}

#[test]
fn write_leaves_layers_with_auto_layer_rules_to_ldtk() {
    let set_cell = |level: &mut Level| layer_mut(level, "Collision").int_grid[6] = 1;
    let csv = "levels[0].layerInstances[1].intGridCsv";
    // The vectors' collision has tiles made by rules.
    check_refused(
        &writer(&text("project.ldtk")),
        set_cell,
        csv,
        ErrorKind::AutoRules,
    );

    // Without them, it is written; with rules of the auto-layer that reads
    // it, it is not.
    let without = |value: &mut Value| {
        *at(value, "levels.0.layerInstances.1.autoLayerTiles") = Value::Array(Vec::new());
    };
    let plain = writer(&variant("project.ldtk", without));
    let mut level = first(&plain);
    set_cell(&mut level);
    assert_eq!(read_back(&written(&plain, &level)), level);
    let sources = [
        (Value::Int(11), true),
        // A source the writer cannot read: every IntGrid counts as read.
        (Value::String("11".into()), true),
        (Value::Null, false),
    ];
    for (source, ruled) in sources {
        let text = variant("project.ldtk", |value| {
            without(value);
            *at(value, "defs.layers.2.autoRuleGroups") = Value::Array(vec![rule_group()]);
            *at(value, "defs.layers.2.autoSourceLayerDefUid") = source.clone();
        });
        let writer = writer(&text);
        let mut level = first(&writer);
        set_cell(&mut level);
        if ruled {
            assert_eq!(
                refused(writer.write(&level, None)),
                (csv.to_string(), ErrorKind::AutoRules),
                "{source:?}"
            );
        } else {
            assert_eq!(read_back(&written(&writer, &level)), level, "{source:?}");
        }
    }

    // An IntGrid's own rules, or rules the writer cannot read.
    let rules = [
        (Value::Array(vec![rule_group()]), true),
        (Value::Object(Vec::new()), true),
        (Value::Null, false),
        (Value::Array(Vec::new()), false),
    ];
    for (groups, ruled) in rules {
        let text = variant("writer.ldtk", |value| {
            *at(value, "defs.layers.1.autoRuleGroups") = groups.clone();
        });
        let writer = writer(&text);
        let mut level = first(&writer);
        layer_mut(&mut level, "Walls").int_grid[5] = 2;
        if ruled {
            assert_eq!(
                refused(writer.write(&level, None)),
                (
                    "levels[0].layerInstances[1].intGridCsv".to_string(),
                    ErrorKind::AutoRules
                ),
                "{groups:?}"
            );
            assert_eq!(
                refused(writer.resize(&first(&writer), 80, 40)),
                ("layerInstances[1]".to_string(), ErrorKind::AutoRules),
                "{groups:?}"
            );
        } else {
            assert_eq!(read_back(&written(&writer, &level)), level, "{groups:?}");
        }
    }

    // A level of a layer of tiles made by rules is not resized.
    let writer = writer(&text("project.ldtk"));
    assert_eq!(
        refused(writer.resize(&first(&writer), 80, 48)),
        ("layerInstances[1]".to_string(), ErrorKind::AutoRules)
    );
    check_refused(
        &writer,
        |level| {
            level.width = 80;
            layer_mut(level, "Entities").columns = 5;
        },
        "levels[0].layerInstances[1]",
        ErrorKind::AutoRules,
    );
}

#[test]
fn resize_refuses_a_level_it_cannot_resize_and_says_where() {
    let writer = writer(&text("writer.ldtk"));
    let level = first(&writer);
    let range = ErrorKind::OutOfRange {
        min: 1,
        max: i64::from(u32::MAX),
    };
    assert_eq!(
        refused(writer.resize(&level, 0, 48)),
        ("pxWid".to_string(), range.clone())
    );
    assert_eq!(
        refused(writer.resize(&level, 64, 0)),
        ("pxHei".to_string(), range)
    );

    let apart = self::writer(&text("writer_apart.ldtk"));
    assert_eq!(
        refused(apart.resize(&first(&apart), 80, 40)),
        ("layerInstances".to_string(), ErrorKind::SavedApart)
    );

    // A layer moved by a cell or more, which LDtk would move again.
    for (member, offset, moved) in [
        ("pxOffsetX", 8, true),
        ("pxOffsetY", -8, true),
        ("pxOffsetX", -7, false),
    ] {
        let text = variant("writer.ldtk", |value| {
            *at(value, &format!("levels.0.layerInstances.3.{member}")) = Value::Int(offset);
        });
        let writer = self::writer(&text);
        let level = first(&writer);
        let resized = writer.resize(&level, 80, 40);
        if moved {
            assert_eq!(
                refused(resized),
                (
                    format!("layerInstances[3].{member}"),
                    ErrorKind::NotEditable
                )
            );
            check_refused(
                &writer,
                |level| {
                    level.width = 80;
                    for layer in level.layers.iter_mut().flatten().take(3) {
                        layer.columns = 5;
                    }
                },
                &format!("levels[0].layerInstances[3].{member}"),
                ErrorKind::NotEditable,
            );
        } else {
            let resized = resized.expect("resized");
            // ceil((80 + 7) / 8)
            assert_eq!(layer(&resized, "Decor").columns, 11);
            assert_eq!(read_back(&written(&writer, &resized)), resized);
        }
    }
}

#[test]
fn entity_refuses_what_it_cannot_make() {
    let writer = writer(&text("writer.ldtk"));
    let level = first(&writer);
    let entities = layer(&level, "Entities");
    assert_eq!(
        refused(writer.entity(layer(&level, "Walls"), HERO, "new", [0, 0])),
        ("layerInstances".to_string(), ErrorKind::NotAnEntityLayer)
    );
    assert_eq!(
        refused(writer.entity(entities, 99, "new", [0, 0])),
        ("defUid".to_string(), ErrorKind::NoSuchEntity { uid: 99 })
    );
    assert_eq!(
        refused(writer.entity(entities, DOOR, "new", [0, 0])),
        (
            "defs.entities[2].fieldDefs[1]".to_string(),
            ErrorKind::UnsupportedField {
                kind: "Array<String>".into()
            }
        )
    );
    let vectors = self::writer(&text("project.ldtk"));
    let vectors_level = first(&vectors);
    assert_eq!(
        refused(vectors.entity(layer(&vectors_level, "Entities"), 20, "new", [0, 0])),
        (
            "defs.entities[0].fieldDefs[5]".to_string(),
            ErrorKind::UnsupportedField {
                kind: "Color".into()
            }
        )
    );
}

#[test]
fn a_field_s_default_is_read_as_ldtk_writes_it() {
    let wrong = ErrorKind::WrongType {
        expected: "a value of the field's type, as LDtk writes one",
    };
    let default = |text: &str| json::parse(text, Limits::default()).expect("JSON");
    let cases = [
        (
            0,
            default(r#"{"id": "V_Float", "params": [1.5]}"#),
            Err(wrong.clone()),
        ),
        (
            0,
            default(r#"{"id": "V_Int", "params": [2147483648]}"#),
            Err(wrong.clone()),
        ),
        (
            0,
            default(r#"{"id": "V_Int", "params": [1, 2]}"#),
            Err(wrong.clone()),
        ),
        (0, default(r#"{"id": "V_Int"}"#), Err(wrong.clone())),
        (0, default("3"), Err(wrong.clone())),
        (
            0,
            default(r#"{"id": "V_Int", "params": [-7]}"#),
            Ok(Value::Int(-7)),
        ),
        (
            1,
            default(r#"{"id": "V_Float", "params": [2]}"#),
            Ok(Value::Float(2.0)),
        ),
        (
            1,
            default(r#"{"id": "V_Float", "params": [2.5]}"#),
            Ok(Value::Float(2.5)),
        ),
        (
            2,
            default(r#"{"id": "V_Bool", "params": [false]}"#),
            Ok(Value::Bool(false)),
        ),
        (
            2,
            default(r#"{"id": "V_Bool", "params": [0]}"#),
            Err(wrong.clone()),
        ),
        (
            3,
            default(r#"{"id": "V_String", "params": ["Kit"]}"#),
            Ok(Value::String("Kit".into())),
        ),
        (
            3,
            default(r#"{"id": "V_String", "params": ["say \"hi\""]}"#),
            Err(ErrorKind::EscapedString),
        ),
        (
            3,
            default(r#"{"id": "V_Int", "params": [1]}"#),
            Err(wrong.clone()),
        ),
        // A file path has no default in LDtk.
        (
            5,
            default(r#"{"id": "V_String", "params": ["x.lua"]}"#),
            Ok(Value::Null),
        ),
        // An enum's is its value's name; with none, it is null.
        (6, Value::Null, Ok(Value::Null)),
        (
            6,
            default(r#"{"id": "V_String", "params": ["Pine"]}"#),
            Ok(Value::String("Pine".into())),
        ),
    ];
    for (field, value, expected) in cases {
        let text = variant("writer.ldtk", |project| {
            *at(
                project,
                &format!("defs.entities.0.fieldDefs.{field}.defaultOverride"),
            ) = value.clone();
        });
        let writer = writer(&text);
        let made = writer.entity(layer(&first(&writer), "Entities"), HERO, "new", [16, 16]);
        match expected {
            Ok(unset) => {
                let made = made.unwrap_or_else(|error| panic!("{value:?}: {error}"));
                assert_eq!(made.fields[field].value, unset, "{value:?}");
            }
            Err(kind) => assert_eq!(
                refused(made),
                (
                    format!("defs.entities[0].fieldDefs[{field}].defaultOverride"),
                    kind
                ),
                "{value:?}"
            ),
        }
    }
}
