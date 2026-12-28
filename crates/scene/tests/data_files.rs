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

//! Data files (roadmap M17.6, ADR-0138): tables written by hand as JSON,
//! encoded as the cook encodes them, loaded through an asset server from
//! memory, and read into structs of the tests' own.

use std::collections::HashMap;

use nadir_assets::{AssetError, AssetPath, AssetServer, FinalizeCtx, OnFailure, Source};
use nadir_codec::{CodecError, Limits, json, kbj};
use nadir_core::Color;
use nadir_scene::{DataFile, FromValue, ReflectContext, ReflectErrorKind, Value};

nadir_scene::reflect_enum! {
    /// An enum, as a schema's `enum` gives one.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Sort { #[default] Gun, Beam }
}

nadir_scene::reflect_struct! {
    /// A row with a field of each type a schema has.
    #[derive(Clone, Debug, PartialEq)]
    struct Weapon {
        id: String,
        sort: Sort,
        damage: f32,
        cooldown: u32,
        guided: bool,
        tint: Color,
        tags: Vec<String>,
        ammo: Option<String>,
    }
}

impl Default for Weapon {
    fn default() -> Self {
        Self {
            id: String::new(),
            sort: Sort::Gun,
            damage: 0.0,
            cooldown: 0,
            guided: false,
            tint: Color::WHITE,
            tags: Vec::new(),
            ammo: None,
        }
    }
}

/// Files in memory, by path.
struct Memory(HashMap<String, Vec<u8>>);

impl Source for Memory {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        self.0
            .get(path.as_str())
            .cloned()
            .ok_or(AssetError::NotFound)
    }
}

/// Loads `bytes`, the file `data/weapons.kbj`, through an asset server.
fn load(bytes: Vec<u8>) -> Result<DataFile, AssetError> {
    let files = HashMap::from([("data/weapons.kbj".to_string(), bytes)]);
    let mut server = AssetServer::with_source(Memory(files), OnFailure::Nothing);
    let file = server.load_now::<DataFile>("data/weapons.kbj", &mut FinalizeCtx::new())?;
    Ok(server.get(file).expect("loaded").clone())
}

/// The data file whose cooked value is `text`, JSON.
fn cooked(text: &str) -> DataFile {
    let value = json::parse(text, Limits::default()).expect("the test's JSON");
    let bytes = kbj::encode(&value, Limits::default()).expect("encodable");
    load(bytes).expect("a data file")
}

#[test]
fn a_table_reads_as_its_rows_whose_missing_fields_keep_their_defaults() {
    let table = cooked(
        r##"[
            { "id": "slug", "sort": "Gun", "damage": 4, "cooldown": 10, "guided": false,
              "tint": "#ffb868", "tags": ["fast", "light"], "ammo": "shells" },
            { "id": "lance", "sort": "Beam", "damage": 0.75 }
        ]"##,
    );
    let rows: Vec<Weapon> = table.read().expect("weapons");
    let slug = Weapon {
        id: "slug".to_string(),
        sort: Sort::Gun,
        damage: 4.0,
        cooldown: 10,
        guided: false,
        tint: Color::rgb(255, 184, 104),
        tags: vec!["fast".to_string(), "light".to_string()],
        ammo: Some("shells".to_string()),
    };
    let lance = Weapon {
        id: "lance".to_string(),
        sort: Sort::Beam,
        damage: 0.75,
        ..Weapon::default()
    };
    assert_eq!(rows, [slug, lance]);
}

#[test]
fn a_file_that_is_not_a_table_reads_as_what_it_holds() {
    let file = cooked(r#"{ "id": "slug", "cooldown": 7 }"#);
    let one: Weapon = file.read().expect("a weapon");
    assert_eq!((one.id.as_str(), one.cooldown), ("slug", 7));
    let empty: Vec<Weapon> = cooked("[]").read().expect("no weapons");
    assert_eq!(empty, []);
}

#[test]
fn an_error_names_the_file_the_row_and_the_field() {
    let table = cooked(r#"[{ "damage": 4 }, { "damage": "lots" }]"#);
    let error = table.read::<Vec<Weapon>>().expect_err("not a number");
    assert_eq!(error.source, "data/weapons.kbj");
    assert_eq!(error.path, "[1].damage");
    assert_eq!(
        error.to_string(),
        "data/weapons.kbj: at `[1].damage`: expected a number, found a string"
    );
    let table = cooked(r#"[{ "sort": "Rocket" }]"#);
    let error = table.read::<Vec<Weapon>>().expect_err("no such sort");
    assert_eq!(
        error.to_string(),
        "data/weapons.kbj: at `[0].sort`: `Rocket` is not a `Sort`: it is one of Gun, Beam"
    );
    let error = cooked("{}").read::<Vec<Weapon>>().expect_err("not a list");
    assert_eq!(
        error.kind,
        ReflectErrorKind::Expected {
            expected: "an array",
            found: "an object"
        }
    );
}

#[test]
fn its_value_reads_in_a_context_of_the_games_own_which_keeps_the_warnings() {
    let table = cooked(r#"[{ "id": "slug", "armor": 3 }]"#);
    assert_eq!(table.path(), "data/weapons.kbj");
    let rows = table.value().as_array().expect("a list");
    assert_eq!(rows[0].get("armor"), Some(&Value::Int(3)));

    let mut cx = ReflectContext::new(table.path());
    let rows = Vec::<Weapon>::from_value(table.value(), &mut cx).expect("weapons");
    assert_eq!(rows[0].id, "slug");
    let left_out: Vec<String> = cx.warnings().iter().map(ToString::to_string).collect();
    assert_eq!(
        left_out,
        ["data/weapons.kbj: `Weapon` has no field `armor`, so it was left out (at `[0]`)"]
    );
}

#[test]
fn a_file_that_is_not_kbj_or_another_kind_of_path_does_not_load() {
    let refused = load(b"id,damage\nslug,4\n".to_vec()).expect_err("CSV is not KBJ");
    assert!(
        matches!(refused, AssetError::Decode(CodecError::Kbj { .. })),
        "{refused}"
    );
    let mut server = AssetServer::with_source(Memory(HashMap::new()), OnFailure::Nothing);
    let mut ctx = FinalizeCtx::new();
    let missing = server.load_now::<DataFile>("data/weapons.kbj", &mut ctx);
    assert_eq!(missing, Err(AssetError::NotFound));
    let source = server.load_now::<DataFile>("data/weapons.csv", &mut ctx);
    assert_eq!(source, Err(AssetError::Extension { expected: &["kbj"] }));
}
