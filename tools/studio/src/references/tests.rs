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

//! The broken references, over cooked files written by hand as the cook
//! writes them: KBJ of the JSON in each test.

use std::path::PathBuf;

use nadir_codec::{json, kbj};

use super::*;

/// A fresh cooked folder for the test `name`.
fn cooked(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!(
        "nadir-studio-references-{name}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// Writes `json` as KBJ at `path` below `folder`.
fn write(folder: &Path, path: &str, json: &str) {
    let value = json::parse(json, Limits::default()).expect("JSON");
    let bytes = kbj::encode(&value, Limits::default()).expect("KBJ");
    let path = folder.join(path);
    fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
    fs::write(path, bytes).expect("written");
}

/// An atlas of the sprites `sprites/gem`, with the clip `shine`, and
/// `sprites/rock`.
const ATLAS: &str = r#"{ "version": 2,
  "pages": [ { "path": "atlas/sprites_0.qoi", "w": 16, "h": 16 } ],
  "sprites": [
    { "name": "sprites/gem",
      "frames": [ { "page": 0, "x": 0, "y": 0, "w": 4, "h": 4,
                    "ox": 0, "oy": 0, "sw": 4, "sh": 4 } ],
      "pivot": [2.0, 4.0],
      "clips": [ { "name": "shine", "loop": true, "frames": [[0, 100]] } ] },
    { "name": "sprites/rock",
      "frames": [ { "page": 0, "x": 4, "y": 0, "w": 4, "h": 4,
                    "ox": 0, "oy": 0, "sw": 4, "sh": 4 } ],
      "pivot": [2.0, 4.0] } ] }"#;

/// A prefab named `name` of `components`.
fn prefab(name: &str, components: &str) -> String {
    format!(r#"{{ "name": "{name}", "components": {{ {components} }} }}"#)
}

/// A level of one entity of each prefab of `prefabs`, in order, from the
/// least id, the first at (0, 8), each next 16 to the right and 8 up.
fn level(prefabs: &[&str]) -> String {
    let entities: Vec<String> = (0_i64..)
        .zip(prefabs)
        .map(|(index, prefab)| {
            format!(
                r#"{{ "id": {}, "prefab": "{prefab}", "position": [{}, {}], "overrides": {{}} }}"#,
                level::MIN_ID + index.unsigned_abs(),
                16 * index,
                8 - 8 * index
            )
        })
        .collect();
    format!(
        r#"{{ "version": 2, "size": [16, 16], "background": [0, 0, 0], "assets": [],
             "tilesets": [], "layers": [], "tall": [], "entities": [{}] }}"#,
        entities.join(", ")
    )
}

/// The cooked files of a project whose references are all whole.
fn whole(folder: &Path) {
    write(folder, "atlas/sprites.kbj", ATLAS);
    write(
        folder,
        "data/prefabs/gem.kbj",
        &prefab(
            "gem",
            r#""Sprite": { "atlas": "atlas/sprites.kbj", "sprite": "sprites/gem", "frame": 0 },
               "Animator": { "clip": "sprites/gem/shine" }, "Gem": {}"#,
        ),
    );
    write(
        folder,
        "data/prefabs/rock.kbj",
        &prefab(
            "rock",
            r#""Sprite": { "atlas": "Atlas/Sprites.kbj", "sprite": "sprites/rock" }"#,
        ),
    );
    write(folder, "levels/field.klvl", &level(&["gem", "rock", "gem"]));
}

fn problem(file: &str, message: &str) -> Problem {
    Problem {
        file: file.to_string(),
        message: message.to_string(),
    }
}

#[test]
fn whole_references_are_no_problem() {
    let folder = cooked("whole");
    whole(&folder);
    // A font's file in the atlas folder is not an atlas, nor read as one.
    fs::create_dir_all(folder.join("atlas/fonts")).expect("a folder");
    fs::write(folder.join("atlas/fonts/menu.font.kbj"), b"not KBJ").expect("written");
    fs::write(folder.join("atlas/menu.font.kbj"), b"not KBJ").expect("written");
    // Nor is a file of another extension, or a folder.
    fs::write(folder.join("atlas/sprites_0.qoi"), b"not KBJ").expect("written");
    fs::create_dir_all(folder.join("data/prefabs/old.kbj")).expect("a folder");
    assert_eq!(check(&folder), []);
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn no_cooked_files_are_no_problem() {
    let folder = cooked("none");
    assert_eq!(check(&folder), []);
    assert_eq!(check(&folder.join("gone")), []);
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn each_broken_reference_is_listed_where_it_is() {
    let folder = cooked("broken");
    whole(&folder);
    write(
        &folder,
        "data/prefabs/a_missing_atlas.kbj",
        &prefab(
            "a_missing_atlas",
            r#""Sprite": { "atlas": "atlas/props.kbj", "sprite": "props/barrel" }"#,
        ),
    );
    write(
        &folder,
        "data/prefabs/b_missing_sprite.kbj",
        &prefab(
            "b_missing_sprite",
            r#""Sprite": { "atlas": "atlas/sprites.kbj", "sprite": "sprites/gems" }"#,
        ),
    );
    write(
        &folder,
        "data/prefabs/c_missing_clip.kbj",
        &prefab(
            "c_missing_clip",
            r#""Animator": { "clip": "sprites/gem/shin" }, "Other": { "clip": "nothing" }"#,
        ),
    );
    write(
        &folder,
        "data/prefabs/d_not_a_path.kbj",
        &prefab(
            "d_not_a_path",
            r#""Sprite": { "atlas": "../atlas/sprites.kbj", "sprite": "sprites/gem" }"#,
        ),
    );
    // A clip named as a sprite of its own, or a clip of a sprite with no
    // clips, is not one.
    write(
        &folder,
        "data/prefabs/e_clip_of_no_sprite.kbj",
        &prefab(
            "e_clip_of_no_sprite",
            r#""Animator": { "clip": "sprites/gem" }, "Sprite": { "atlas": "atlas/sprites.kbj" }"#,
        ),
    );
    write(
        &folder,
        "data/prefabs/f_clip_of_rock.kbj",
        &prefab(
            "f_clip_of_rock",
            r#""Animator": { "clip": "sprites/rock/shine" }"#,
        ),
    );
    write(
        &folder,
        "levels/cave.klvl",
        &level(&["gem", "slime", "rock", "bat"]),
    );
    let error = AssetPath::new("../atlas/sprites.kbj").expect_err("not an asset path");
    assert_eq!(
        check(&folder),
        [
            problem(
                "data/prefabs/a_missing_atlas.kbj",
                "its Sprite's atlas `atlas/props.kbj` is not cooked"
            ),
            problem(
                "data/prefabs/b_missing_sprite.kbj",
                "its Sprite's sprite `sprites/gems` is not in `atlas/sprites.kbj`"
            ),
            problem(
                "data/prefabs/c_missing_clip.kbj",
                "its Animator's clip `sprites/gem/shin` is a clip of no cooked atlas"
            ),
            problem(
                "data/prefabs/d_not_a_path.kbj",
                &format!("its Sprite's atlas `../atlas/sprites.kbj` is not an asset path: {error}")
            ),
            problem(
                "data/prefabs/e_clip_of_no_sprite.kbj",
                "its Animator's clip `sprites/gem` is a clip of no cooked atlas"
            ),
            problem(
                "data/prefabs/f_clip_of_rock.kbj",
                "its Animator's clip `sprites/rock/shine` is a clip of no cooked atlas"
            ),
            problem(
                "levels/cave.klvl",
                &format!(
                    "the entity {} at (16, 0) names the prefab `slime`, which is not cooked",
                    level::MIN_ID + 1
                )
            ),
            problem(
                "levels/cave.klvl",
                &format!(
                    "the entity {} at (48, -16) names the prefab `bat`, which is not cooked",
                    level::MIN_ID + 3
                )
            ),
        ]
    );
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn a_field_of_the_wrong_type_is_left_to_the_game() {
    let folder = cooked("types");
    whole(&folder);
    write(
        &folder,
        "data/prefabs/odd.kbj",
        &prefab(
            "odd",
            r#""Sprite": { "atlas": 5, "sprite": "sprites/nothing" },
               "Animator": { "clip": ["sprites/gem/shine"] }"#,
        ),
    );
    // With an atlas and no sprite, only the atlas is checked.
    write(
        &folder,
        "data/prefabs/plain.kbj",
        &prefab(
            "plain",
            r#""Sprite": { "atlas": "atlas/sprites.kbj", "sprite": 3 }"#,
        ),
    );
    assert_eq!(check(&folder), []);
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn a_file_that_cannot_be_read_is_a_problem() {
    let folder = cooked("unread");
    whole(&folder);
    let garbage = b"not KBJ at all";
    fs::write(folder.join("data/prefabs/broken.kbj"), garbage).expect("written");
    fs::write(folder.join("levels/broken.klvl"), garbage).expect("written");
    fs::write(folder.join("atlas/broken.kbj"), garbage).expect("written");
    write(
        &folder,
        "data/prefabs/uses_broken.kbj",
        &prefab(
            "uses_broken",
            r#""Sprite": { "atlas": "atlas/broken.kbj", "sprite": "x" }"#,
        ),
    );
    // An entity of a prefab whose file is there, but cannot be read, names
    // a prefab that is cooked.
    write(&folder, "levels/field.klvl", &level(&["gem", "broken"]));
    let prefab_error = prefab::parse(garbage, Limits::default())
        .expect_err("not a prefab")
        .to_string();
    let atlas_error = atlas::parse(garbage, Limits::default())
        .expect_err("not an atlas")
        .to_string();
    let level_error = level::parse(garbage, Limits::default())
        .expect_err("not a level")
        .to_string();
    assert_eq!(
        check(&folder),
        [
            problem(
                "data/prefabs/broken.kbj",
                &format!("it cannot be read: {prefab_error}")
            ),
            problem(
                "atlas/broken.kbj",
                &format!("it cannot be read: {atlas_error}")
            ),
            problem(
                "data/prefabs/uses_broken.kbj",
                &format!("its Sprite's atlas `atlas/broken.kbj` cannot be read: {atlas_error}")
            ),
            problem(
                "levels/broken.klvl",
                &format!("it cannot be read: {level_error}")
            ),
        ]
    );
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn an_atlas_outside_the_atlas_folder_is_read_when_named() {
    let folder = cooked("elsewhere");
    whole(&folder);
    write(&folder, "props/props.kbj", ATLAS);
    write(
        &folder,
        "data/prefabs/prop.kbj",
        &prefab(
            "prop",
            r#""Sprite": { "atlas": "props/props.kbj", "sprite": "sprites/rock" }"#,
        ),
    );
    write(
        &folder,
        "data/prefabs/prop_two.kbj",
        &prefab(
            "prop_two",
            r#""Sprite": { "atlas": "props/props.kbj", "sprite": "sprites/stone" }"#,
        ),
    );
    assert_eq!(
        check(&folder),
        [problem(
            "data/prefabs/prop_two.kbj",
            "its Sprite's sprite `sprites/stone` is not in `props/props.kbj`"
        )]
    );
    fs::remove_dir_all(&folder).expect("removed");
}

#[test]
fn a_file_longer_than_the_bound_is_not_read() {
    let folder = cooked("long");
    let path = folder.join("long.kbj");
    fs::write(&path, [0; 10]).expect("written");
    assert_eq!(read_bounded(&path, 10).expect("read"), [0; 10]);
    let error = read_bounded(&path, 9).expect_err("too long");
    assert_eq!(error.to_string(), "it is longer than 9 bytes");
    fs::remove_dir_all(&folder).expect("removed");
}

/// The sandbox's cooked files, which `cargo xtask cook` makes, as `cargo
/// xtask ci` does before the tests.
#[test]
fn the_sandbox_s_cooked_files_have_no_broken_references() {
    let cooked = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/cooked"));
    assert!(
        cooked.join("data/prefabs/gem.kbj").is_file() && cooked.join("levels/field.klvl").is_file(),
        "the sandbox's assets are not cooked: run `cargo xtask cook`"
    );
    assert_eq!(check(cooked), []);
}
