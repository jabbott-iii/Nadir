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

//! The edits, on the layers of nadir-codec's writer vectors: `writer.ldtk`
//! has a level `Cave` of 64 × 48 pixels, with
//!
//! - `Entities`, of cells of 16: a `Hero` at (24, 32), its pivot at its
//!   bottom middle, 16 × 16; a `Marker` at (-8, 8), its pivot at its
//!   top-left corner, 8 × 8; a `Door` at (48, 48), its pivot at its
//!   bottom-right corner, 16 × 32; and a `Marker` at (56, 40);
//! - `Walls`, an IntGrid of 4 × 3 cells of 16, of the values 1 and 2:
//!   `1,1,1,1, 1,0,2,1, 1,0,0,1`;
//! - `Ground`, tiles of 16 from the set `Padded` (7 × 3 tiles, 0 to 20):
//!   tiles 0 and 8 both at cell (0, 0), 8 drawn last, 3 flipped across at
//!   (1, 1), and 20 at (3, 2);
//! - `Decor`, tiles of 8, 8 × 7 cells, offset by (4, -4).

use nadir_codec::Limits;
use nadir_codec::json::Value;
use nadir_codec::ldtk::{self, LayerInstance, Project, TilesetDef};
use nadir_codec::prefab;

use super::*;

const WRITER: &str = include_str!("../../../../../crates/codec/tests/ldtk/writer.ldtk");

fn project() -> Project {
    ldtk::parse_project(WRITER, Limits::default()).expect("the writer's vector reads")
}

fn layer(name: &str) -> LayerInstance {
    project().levels[0]
        .layers
        .as_ref()
        .expect("the level's layers")
        .iter()
        .find(|layer| layer.identifier == name)
        .cloned()
        .unwrap_or_else(|| panic!("no layer `{name}`"))
}

fn tileset() -> TilesetDef {
    project().tilesets[0].clone()
}

/// The tiles placed by hand, each as its tile, place and flips.
fn tiles(layer: &LayerInstance) -> Vec<(u32, [i32; 2], u8)> {
    layer
        .grid_tiles
        .iter()
        .map(|tile| (tile.tile, tile.px, tile.flip))
        .collect()
}

#[test]
fn a_place_is_in_the_cell_under_it_past_its_layer_s_offset() {
    let ground = layer("Ground");
    for (at, cell) in [
        ((0.0, 0.0), Some([0, 0])),
        ((15.9, 47.9), Some([0, 2])),
        ((63.9, 16.0), Some([3, 1])),
        ((64.0, 0.0), None),
        ((0.0, 48.0), None),
        ((-0.1, 0.0), None),
        ((f32::NAN, 0.0), None),
        ((f32::INFINITY, 0.0), None),
    ] {
        assert_eq!(cell_at(&ground, Vec2::new(at.0, at.1)), cell, "{at:?}");
    }
    let decor = layer("Decor");
    for (at, cell) in [
        ((4.0, -4.0), Some([0, 0])),
        ((3.9, 0.0), None),
        ((4.0, -4.1), None),
        ((67.9, 51.9), Some([7, 6])),
        ((68.0, 0.0), None),
    ] {
        assert_eq!(cell_at(&decor, Vec2::new(at.0, at.1)), cell, "{at:?}");
    }
}

#[test]
fn a_line_of_cells_runs_from_its_start_to_its_end_with_no_gaps() {
    let line_of = |from: Cell, to: Cell| {
        let mut out = Vec::new();
        line(from, to, &mut out);
        out
    };
    assert_eq!(line_of([0, 0], [3, 1]), [[0, 0], [1, 0], [2, 1], [3, 1]]);
    assert_eq!(line_of([3, 1], [0, 0]), [[3, 1], [2, 1], [1, 0], [0, 0]]);
    assert_eq!(line_of([2, 2], [2, 2]), [[2, 2]]);
    assert_eq!(line_of([1, 0], [1, 3]), [[1, 0], [1, 1], [1, 2], [1, 3]]);
    assert_eq!(line_of([3, 0], [0, 3]), [[3, 0], [2, 1], [1, 2], [0, 3]]);
    // The ends of `u32` do not overflow.
    assert_eq!(
        line_of([u32::MAX, 0], [u32::MAX - 1, 0]),
        [[u32::MAX, 0], [u32::MAX - 1, 0]]
    );
    // Any line: from its start to its end, each cell beside the one before,
    // as many as its longer side's cells.
    let mut rng = Pcg32::new(12, 3);
    for _ in 0..1_000 {
        let from = [rng.range(0..40_u32), rng.range(0..40_u32)];
        let to = [rng.range(0..40_u32), rng.range(0..40_u32)];
        let cells = line_of(from, to);
        assert_eq!(cells.first(), Some(&from));
        assert_eq!(cells.last(), Some(&to));
        let longer = from[0].abs_diff(to[0]).max(from[1].abs_diff(to[1]));
        assert_eq!(cells.len(), longer as usize + 1, "{from:?} to {to:?}");
        for pair in cells.windows(2) {
            let step = pair[0][0]
                .abs_diff(pair[1][0])
                .max(pair[0][1].abs_diff(pair[1][1]));
            assert_eq!(step, 1, "{from:?} to {to:?}: {cells:?}");
        }
    }
}

#[test]
fn a_tile_painted_takes_the_place_of_those_in_its_cell() {
    let tileset = tileset();
    let mut ground = layer("Ground");
    assert_eq!(tile_at(&ground, [0, 0]), Some(8), "the one drawn last");
    assert!(paint_tile(&mut ground, &tileset, [0, 0], 5));
    assert_eq!(
        tiles(&ground),
        [(5, [0, 0], 0), (3, [16, 16], 1), (20, [48, 32], 0)]
    );
    // Its corner in the image, past the set's padding and spacing.
    assert_eq!(ground.grid_tiles[0].src, [2 + 5 * 17, 2]);
    assert_eq!(ground.grid_tiles[0].alpha, 1.0);
    assert!(!paint_tile(&mut ground, &tileset, [0, 0], 5), "no change");
    // The same tile, flipped, is unflipped.
    assert!(paint_tile(&mut ground, &tileset, [1, 1], 3));
    assert_eq!(tiles(&ground)[1], (3, [16, 16], 0));
    // An empty cell's tile goes after the others.
    assert!(paint_tile(&mut ground, &tileset, [2, 0], 20));
    assert_eq!(tiles(&ground)[3], (20, [32, 0], 0));
    assert_eq!(tile_at(&ground, [2, 0]), Some(20));
    // A cell past the layer's, and a tile past the set's, change nothing.
    let before = ground.clone();
    assert!(!paint_tile(&mut ground, &tileset, [4, 0], 1));
    assert!(!paint_tile(&mut ground, &tileset, [0, 3], 1));
    assert!(!paint_tile(&mut ground, &tileset, [1, 0], 21));
    assert_eq!(ground, before);
    // In cells of 8, offset: the corner is before the offset.
    let mut decor = layer("Decor");
    assert!(paint_tile(&mut decor, &tileset, [7, 6], 4));
    assert_eq!(tiles(&decor)[1], (4, [56, 48], 0));
}

#[test]
fn erasing_a_cell_takes_every_tile_in_it() {
    let mut ground = layer("Ground");
    assert!(erase_tile(&mut ground, [0, 0]));
    assert_eq!(tiles(&ground), [(3, [16, 16], 1), (20, [48, 32], 0)]);
    assert_eq!(tile_at(&ground, [0, 0]), None);
    assert!(!erase_tile(&mut ground, [0, 0]));
    assert!(!erase_tile(&mut ground, [2, 2]));
    assert!(erase_tile(&mut ground, [3, 2]));
    assert_eq!(tiles(&ground), [(3, [16, 16], 1)]);
}

#[test]
fn a_fill_takes_the_cells_joined_to_its_start_that_hold_what_it_holds() {
    let tileset = tileset();
    let mut ground = layer("Ground");
    // The 9 empty cells are joined: (0, 0), (1, 1) and (3, 2) have tiles.
    assert!(fill_tiles(&mut ground, &tileset, [1, 0], Some(5)));
    let mut expected = vec![
        (0, [0, 0], 0),
        (8, [0, 0], 0),
        (3, [16, 16], 1),
        (20, [48, 32], 0),
    ];
    for cell in [
        [1, 0],
        [2, 0],
        [3, 0],
        [0, 1],
        [2, 1],
        [3, 1],
        [0, 2],
        [1, 2],
        [2, 2],
    ] {
        expected.push((5, [cell[0] * 16, cell[1] * 16], 0));
    }
    assert_eq!(tiles(&ground), expected);
    assert!(
        !fill_tiles(&mut ground, &tileset, [2, 0], Some(5)),
        "no change"
    );
    // A cell of tiles 0 and 8 holds 8: it alone, and both its tiles go.
    assert!(fill_tiles(&mut ground, &tileset, [0, 0], Some(6)));
    assert_eq!(tiles(&ground)[..2], [(3, [16, 16], 1), (20, [48, 32], 0)]);
    assert_eq!(tile_at(&ground, [0, 0]), Some(6));
    assert_eq!(ground.grid_tiles.len(), 12);
    // Emptied: the 5s go, alone.
    assert!(fill_tiles(&mut ground, &tileset, [3, 0], None));
    assert_eq!(
        tiles(&ground),
        [(3, [16, 16], 1), (20, [48, 32], 0), (6, [0, 0], 0)]
    );
    // Past the layer, a tile past the set: nothing.
    let before = ground.clone();
    assert!(!fill_tiles(&mut ground, &tileset, [4, 0], Some(1)));
    assert!(!fill_tiles(&mut ground, &tileset, [1, 0], Some(21)));
    assert!(!fill_tiles(&mut ground, &tileset, [1, 0], None));
    assert_eq!(ground, before);
}

#[test]
fn intgrid_cells_are_set_and_filled_by_value() {
    let mut walls = layer("Walls");
    assert_eq!(cell_value(&walls, [2, 1]), Some(2));
    assert_eq!(cell_value(&walls, [1, 1]), Some(0));
    assert_eq!(cell_value(&walls, [4, 0]), None);
    assert!(set_cell(&mut walls, [1, 1], 2));
    assert!(!set_cell(&mut walls, [1, 1], 2));
    assert!(!set_cell(&mut walls, [0, 3], 1));
    assert_eq!(walls.int_grid, [1, 1, 1, 1, 1, 2, 2, 1, 1, 0, 0, 1]);

    let mut walls = layer("Walls");
    // The ring of 1s, joined, and not the 2 or the 0s inside it.
    assert!(fill_cells(&mut walls, [0, 0], 2));
    assert_eq!(walls.int_grid, [2, 2, 2, 2, 2, 0, 2, 2, 2, 0, 0, 2]);
    assert!(fill_cells(&mut walls, [1, 2], 1));
    assert_eq!(walls.int_grid, [2, 2, 2, 2, 2, 1, 2, 2, 2, 1, 1, 2]);
    assert!(!fill_cells(&mut walls, [1, 2], 1), "no change");
    assert!(!fill_cells(&mut walls, [9, 9], 1));
    // A layer whose cells are not its grid's (none here) is left alone.
    let mut entities = layer("Entities");
    assert!(!fill_cells(&mut entities, [0, 0], 1));
    assert!(!set_cell(&mut entities, [0, 0], 1));
}

#[test]
fn an_entity_is_found_where_it_covers_the_level_about_its_pivot() {
    let mut entities = layer("Entities");
    let rect = |index: usize| entity_rect(&entities.entities[index], entities.offset);
    let corners = |min: (f32, f32), max: (f32, f32)| {
        Rect::new(Vec2::new(min.0, min.1), Vec2::new(max.0, max.1))
    };
    assert_eq!(rect(0), corners((16.0, 16.0), (32.0, 32.0)), "the hero");
    assert_eq!(rect(1), corners((-8.0, 8.0), (0.0, 16.0)), "the marker");
    assert_eq!(rect(2), corners((32.0, 16.0), (48.0, 48.0)), "the door");
    for (at, found) in [
        ((20.0, 20.0), Some(0)),
        ((16.0, 16.0), Some(0)),
        ((32.0, 20.0), Some(2)),
        ((47.9, 47.9), Some(2)),
        ((48.0, 47.0), None),
        ((-8.0, 8.0), Some(1)),
        ((60.0, 44.0), Some(3)),
        ((8.0, 40.0), None),
        ((f32::NAN, 20.0), None),
    ] {
        assert_eq!(
            entity_under(&entities, Vec2::new(at.0, at.1)),
            found,
            "{at:?}"
        );
    }
    // Over the hero, the door drawn after it is found.
    entities.entities[2].px = [32, 32];
    assert_eq!(entity_under(&entities, Vec2::new(20.0, 20.0)), Some(2));
    // A layer's offset moves them.
    let mut decor = layer("Decor");
    decor.entities = entities.entities.clone();
    assert_eq!(
        entity_rect(&decor.entities[0], decor.offset),
        corners((20.0, 12.0), (36.0, 28.0))
    );
}

#[test]
fn an_entity_is_placed_on_the_grid_as_ldtk_snaps_it_or_where_it_is_put() {
    let entities = layer("Entities");
    let at = Vec2::new(20.0, 20.0);
    // In cell (1, 1): the hero's place, its pivot at the cell's bottom
    // middle.
    assert_eq!(place_at(&entities, [0.5, 1.0], at, true), [24, 32]);
    assert_eq!(place_at(&entities, [0.0, 0.0], at, true), [16, 16]);
    assert_eq!(place_at(&entities, [1.0, 1.0], at, true), [32, 32]);
    assert_eq!(place_at(&entities, [0.5, 1.0], at, false), [20, 20]);
    assert_eq!(
        place_at(&entities, [0.5, 1.0], Vec2::new(20.6, 19.4), false),
        [21, 19]
    );
    // Left of the level, in its cell -1.
    assert_eq!(
        place_at(&entities, [0.0, 0.0], Vec2::new(-3.0, 5.0), true),
        [-16, 0]
    );
    assert_eq!(
        place_at(&entities, [0.5, 1.0], Vec2::new(f32::NAN, 1e12), false),
        [0, i32::MAX]
    );
    // A layer's offset is taken off.
    let decor = layer("Decor");
    assert_eq!(
        place_at(&decor, [0.0, 0.0], Vec2::new(4.0, -4.0), true),
        [0, 0]
    );
    assert_eq!(
        place_at(&decor, [0.0, 0.0], Vec2::new(14.0, 6.0), false),
        [10, 10]
    );
}

#[test]
fn a_drag_moves_by_the_nearest_whole_cells_or_pixels() {
    // Snapped to 16: 10 is nearer a cell than none, -7 nearer none.
    assert_eq!(
        dragged_to([8, 8], Vec2::ZERO, Vec2::new(10.0, -7.0), 16, true),
        [24, 8]
    );
    assert_eq!(
        dragged_to([8, 8], Vec2::ZERO, Vec2::new(-10.0, 25.0), 16, true),
        [-8, 40]
    );
    // Not snapped: the nearest pixel.
    assert_eq!(
        dragged_to([8, 8], Vec2::splat(0.5), Vec2::new(3.1, -2.2), 16, false),
        [11, 5]
    );
    // A grid of 0 is taken as 1; a move past an `i32` stops at its end.
    assert_eq!(
        dragged_to([8, 8], Vec2::ZERO, Vec2::new(2.6, 0.0), 0, true),
        [11, 8]
    );
    assert_eq!(
        dragged_to(
            [i32::MAX - 1, 0],
            Vec2::ZERO,
            Vec2::new(1e12, f32::NAN),
            16,
            false
        ),
        [i32::MAX, 0]
    );
}

#[test]
fn an_entity_moved_takes_the_cell_ldtk_gives_its_place() {
    let mut entities = layer("Entities");
    let door = entities
        .entities
        .iter()
        .position(|entity| entity.identifier == "Door")
        .expect("the door");
    // Its pivot at its far edges: the place 1 less, over the grid.
    assert_eq!(entities.entities[door].pivot, [1.0, 1.0]);
    assert!(move_entity(&mut entities, door, [64, 33]));
    assert_eq!(
        (entities.entities[door].px, entities.entities[door].cell),
        ([64, 33], [3, 2])
    );
    // Toward zero left of the level.
    assert!(move_entity(&mut entities, door, [-20, 0]));
    assert_eq!(entities.entities[door].cell, [-1, 0]);
    // The hero's pivot at its bottom middle.
    let hero = entities
        .entities
        .iter()
        .position(|entity| entity.identifier == "Hero")
        .expect("the hero");
    assert!(move_entity(&mut entities, hero, [32, 32]));
    assert_eq!(entities.entities[hero].cell, [2, 1]);
    // Where it is, or no such entity: no move.
    assert!(!move_entity(&mut entities, hero, [32, 32]));
    assert!(!move_entity(&mut entities, 99, [0, 0]));
}

#[test]
fn a_field_is_edited_by_its_type() {
    for (kind, edited) in [
        ("Int", FieldKind::Int),
        ("Float", FieldKind::Float),
        ("Bool", FieldKind::Bool),
        ("String", FieldKind::Text),
        ("Multilines", FieldKind::Text),
        ("FilePath", FieldKind::FilePath),
        ("LocalEnum.Kind", FieldKind::Enum),
        ("ExternEnum.Mood", FieldKind::Enum),
        ("Array<String>", FieldKind::Other),
        ("Array<Int>", FieldKind::Other),
        ("Color", FieldKind::Other),
        ("Point", FieldKind::Other),
        ("EntityRef", FieldKind::Other),
        ("Tile", FieldKind::Other),
        ("LocalEnum", FieldKind::Other),
    ] {
        assert_eq!(field_kind(kind), edited, "{kind}");
    }
}

#[test]
fn a_field_s_text_is_read_as_a_value_of_its_type() {
    use FieldError::{NumberWanted, Untyped, WholeWanted};
    let string = |text: &str| Ok(Value::String(text.to_string()));
    for (kind, text, value) in [
        (FieldKind::Int, " 42 ", Ok(Value::Int(42))),
        (FieldKind::Int, "-7", Ok(Value::Int(-7))),
        (FieldKind::Int, "", Ok(Value::Null)),
        (FieldKind::Int, "  ", Ok(Value::Null)),
        (FieldKind::Int, "4.5", Err(WholeWanted)),
        (FieldKind::Int, "99999999999999999999", Err(WholeWanted)),
        (FieldKind::Int, "four", Err(WholeWanted)),
        (FieldKind::Float, "1.5", Ok(Value::Float(1.5))),
        (FieldKind::Float, " 2 ", Ok(Value::Float(2.0))),
        (FieldKind::Float, "", Ok(Value::Null)),
        (FieldKind::Float, "inf", Err(NumberWanted)),
        (FieldKind::Float, "NaN", Err(NumberWanted)),
        (FieldKind::Float, "1e999", Err(NumberWanted)),
        (FieldKind::Float, "x", Err(NumberWanted)),
        (FieldKind::Text, "", string("")),
        (FieldKind::Text, " a b ", string(" a b ")),
        (FieldKind::FilePath, "", Ok(Value::Null)),
        (
            FieldKind::FilePath,
            "scripts/a.lua",
            string("scripts/a.lua"),
        ),
        (FieldKind::Enum, " Oak ", string("Oak")),
        (FieldKind::Enum, "", Ok(Value::Null)),
        (FieldKind::Bool, "true", Err(Untyped)),
        (FieldKind::Other, "[1]", Err(Untyped)),
    ] {
        assert_eq!(parse_field(kind, text), value, "{kind:?} {text:?}");
    }
    for (value, text) in [
        (Value::Null, ""),
        (Value::String("Ada".into()), "Ada"),
        (Value::String(String::new()), ""),
        (Value::Int(5), "5"),
        (Value::Float(1.5), "1.5"),
        (Value::Bool(true), "true"),
        (
            Value::Array(vec![Value::String("Gold".into())]),
            r#"["Gold"]"#,
        ),
    ] {
        assert_eq!(field_text(&value), text);
    }
    // A number shown is read back as itself.
    for value in [Value::Int(i64::MIN), Value::Float(0.1), Value::Float(-2.0)] {
        let kind = match value {
            Value::Int(_) => FieldKind::Int,
            _ => FieldKind::Float,
        };
        assert_eq!(parse_field(kind, &field_text(&value)), Ok(value));
    }
    assert_eq!(WholeWanted.message(), "not a whole number");
    assert_eq!(NumberWanted.message(), "not a number");
    assert_eq!(Untyped.message(), "not edited as text");
}

/// A library of the prefabs `base` (`Health` 3 of 3, regen 1) and `hero`,
/// which extends it (`Health` max 5, `Mover` speed x 2), and `lost`, which
/// extends one not loaded.
fn library() -> PrefabLibrary {
    let mut library = PrefabLibrary::new();
    for text in [
        r#"{"name": "base", "components": {"Health": {"current": 3, "max": 3, "regen": 1}}}"#,
        r#"{"name": "hero", "extends": "base",
            "components": {"Health": {"max": 5}, "Mover": {"speed": {"x": 2}}}}"#,
        r#"{"name": "lost", "extends": "gone", "components": {"Health": {"max": 1}}}"#,
    ] {
        let value = json::parse(text, Limits::default()).expect("JSON");
        let file = prefab::read(&value).expect("a prefab");
        library.insert("test", file);
    }
    library
}

#[test]
fn a_field_overrides_the_value_its_prefab_s_chain_gives_last() {
    let library = library();
    let value = |text: &str| PrefabValue::Value(text.to_string());
    for (prefab, field, expected) in [
        ("hero", "Health__max", value("5")),
        ("hero", "Health__regen", value("1")),
        ("hero", "Health__current", value("3")),
        ("base", "Health__max", value("3")),
        ("hero", "Mover__speed__x", value("2")),
        ("hero", "Mover__speed", value(r#"{"x":2}"#)),
        ("hero", "Mover__speed__y", PrefabValue::Default),
        ("hero", "Health__shield", PrefabValue::Default),
        ("hero", "Armor__value", PrefabValue::Default),
        ("hero", "Health__max__x", PrefabValue::Default),
        ("hero", "Health", PrefabValue::NotAnOverride),
        ("hero", "Health__", PrefabValue::NotAnOverride),
        ("hero", "__max", PrefabValue::NotAnOverride),
        ("hero", "Health____max", PrefabValue::NotAnOverride),
        ("hero", "", PrefabValue::NotAnOverride),
    ] {
        assert_eq!(
            prefab_value(&library, prefab, field),
            expected,
            "{prefab} {field}"
        );
    }
    assert!(matches!(
        prefab_value(&library, "ghost", "Health__max"),
        PrefabValue::Missing(why) if why.contains("ghost")
    ));
    assert!(matches!(
        prefab_value(&library, "lost", "Health__max"),
        PrefabValue::Missing(why) if why.contains("gone")
    ));
}

#[test]
fn identifiers_are_named_in_snake_case_as_the_cook_names_them() {
    // The cook's own examples (`tools/cook/src/level.rs`).
    for (identifier, name) in [
        ("Tree", "tree"),
        ("EnemyBase", "enemy_base"),
        ("Level_0", "level_0"),
        ("Big_Tree", "big_tree"),
        ("HTTPGate", "http_gate"),
        ("Level2B", "level2_b"),
        ("rock", "rock"),
        ("Été", "Été"),
        ("SavePoint", "save_point"),
        ("", ""),
        ("A", "a"),
    ] {
        assert_eq!(snake_case(identifier), name, "{identifier}");
    }
}

#[test]
fn a_new_iid_is_a_version_4_uuid_from_its_generator() {
    let mut rng = Pcg32::new(7, 1);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..1_000 {
        let iid = new_iid(&mut rng);
        let groups: Vec<&str> = iid.split('-').collect();
        assert_eq!(
            groups.iter().map(|group| group.len()).collect::<Vec<_>>(),
            [8, 4, 4, 4, 12],
            "{iid}"
        );
        assert!(
            iid.chars()
                .all(|c| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c)),
            "{iid}"
        );
        assert!(groups[2].starts_with('4'), "{iid}");
        assert!(groups[3].starts_with(['8', '9', 'a', 'b']), "{iid}");
        assert!(seen.insert(iid));
    }
    // The same generator gives the same iids.
    assert_eq!(
        new_iid(&mut Pcg32::new(7, 1)),
        new_iid(&mut Pcg32::new(7, 1))
    );
}
