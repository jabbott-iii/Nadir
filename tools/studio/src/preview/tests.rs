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

//! The previews' parts, and each kind's preview of the workspace's own
//! project, the sandbox's, as `cargo xtask cook` cooks it.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::{env, fs, process};

use nadir::App;
use nadir::assets::{Asset as _, AssetError, DecodeCtx, OnFailure};
use nadir::render::{UiDraw, UiList};
use nadir_codec::cook_report::State;
use nadir_core::{GenIndex, UVec2};
use nadir_debug::{DebugInput, DebugUi, TextMetrics};

use super::*;
use crate::files::{CookedFolder, StudioFiles};
use crate::saved::Saved;

/// The workspace's file at `path`.
fn workspace(path: &str) -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")).join(path)
}

/// A fresh folder for the test `name`.
fn folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("nadir-studio-preview-{name}-{}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// `text`, JSON or JSONC, as a value.
fn value(text: &str) -> Value {
    json::parse(text, Limits::default()).expect("the test's JSON")
}

#[test]
fn a_path_s_stem_leaves_out_its_name_s_last_extension() {
    assert_eq!(stem("sprites/gem.png"), "sprites/gem");
    assert_eq!(stem("fonts/menu.fnt"), "fonts/menu");
    assert_eq!(stem("audio/sfx/step.wav"), "audio/sfx/step");
    assert_eq!(stem("levels/x.tar.gz"), "levels/x.tar");
    assert_eq!(stem("plain"), "plain");
    // A dot in a folder's name, or at the start of the file's, is no
    // extension.
    assert_eq!(stem("a.b/c"), "a.b/c");
    assert_eq!(stem("sprites/.hidden"), "sprites/.hidden");
    assert_eq!(stem("name."), "name");
}

/// An atlas of one sprite of three frames, and its clips, by name: `loop`
/// of 100 and 50 ms, and `once` of 250, 40 and 1000 ms.
fn clips() -> AtlasSprite {
    let frame =
        r#"{ "page": 0, "x": 0, "y": 0, "w": 8, "h": 8, "ox": 0, "oy": 0, "sw": 8, "sh": 8 }"#;
    let text = format!(
        r#"{{ "version": 2,
            "pages": [ {{ "path": "atlas/sprites_0.qoi", "w": 64, "h": 64 }} ],
            "sprites": [ {{ "name": "sprites/blink",
                "frames": [ {frame}, {frame}, {frame} ],
                "pivot": [4.0, 8.0],
                "clips": [ {{ "name": "loop", "loop": true, "frames": [[2, 100], [0, 50]] }},
                           {{ "name": "once", "loop": false, "frames": [[0, 250], [1, 40], [2, 1000]] }} ] }} ] }}"#
    );
    let bytes = kbj::encode(&value(&text), Limits::default()).expect("encodable");
    let atlas = Atlas::decode(
        &bytes,
        &DecodeCtx::new("atlas/sprites.kbj", Limits::default()),
    )
    .expect("an atlas");
    atlas.sprite("sprites/blink").expect("the sprite").clone()
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn a_clip_played_once_stops_on_its_last_frame() {
    let sprite = clips();
    let once = &sprite.clips()[1];
    let shown: Vec<usize> = [0, 249, 250, 289, 290, 1289, 1290, 60_000]
        .map(|time| clip_frame(once, ms(time)))
        .to_vec();
    assert_eq!(shown, [0, 0, 1, 1, 2, 2, 2, 2]);
}

#[test]
fn a_looping_clip_starts_again_after_its_length() {
    let sprite = clips();
    let looping = &sprite.clips()[0];
    let shown: Vec<usize> = [0, 99, 100, 149, 150, 249, 250, 1_000_000]
        .map(|time| clip_frame(looping, ms(time)))
        .to_vec();
    // 1,000,000 ms is 6,666 loops of 150 ms and 100 ms more.
    assert_eq!(shown, [2, 2, 0, 0, 2, 2, 0, 0]);
}

#[test]
fn an_image_shows_its_clip_s_frame_or_else_its_first() {
    let mut image = Image {
        atlas: "atlas/sprites.kbj".to_string(),
        sprite: clips(),
        pages: Vec::new(),
        clip: 0,
        time: ms(120),
    };
    assert_eq!(image.frame(), 0);
    image.clip = 1;
    assert_eq!(image.frame(), 0);
    image.time = ms(260);
    assert_eq!(image.frame(), 1);
    // A clip it has not got.
    image.clip = 2;
    assert_eq!(image.frame(), 0);
}

#[test]
fn an_image_is_magnified_by_the_largest_whole_zoom_that_fits() {
    let zoom_of = |size: (f32, f32), room: (f32, f32)| {
        zoom(Vec2::new(size.0, size.1), Vec2::new(room.0, room.1))
    };
    assert_eq!(zoom_of((16.0, 16.0), (100.0, 100.0)), 6.0);
    assert_eq!(zoom_of((16.0, 8.0), (32.0, 100.0)), 2.0);
    assert_eq!(zoom_of((16.0, 8.0), (100.0, 16.0)), 2.0);
    // At most 16, and at least 1, even when it does not fit.
    assert_eq!(zoom_of((2.0, 2.0), (1000.0, 1000.0)), MAX_ZOOM);
    assert_eq!(zoom_of((100.0, 10.0), (50.0, 50.0)), 1.0);
    // An empty image, or one of no size, at 1.
    assert_eq!(zoom_of((0.0, 10.0), (100.0, 100.0)), 1.0);
    assert_eq!(zoom_of((10.0, -1.0), (100.0, 100.0)), 1.0);
    assert_eq!(zoom_of((f32::NAN, 10.0), (100.0, 100.0)), 1.0);
    assert_eq!(zoom_of((10.0, 10.0), (f32::NAN, f32::NAN)), 1.0);
}

#[test]
fn a_waveform_is_the_loudest_sample_of_each_column() {
    assert_eq!(peaks(&[], 1), Vec::<f32>::new());
    // Fewer frames than columns: a column a frame, of all its channels.
    assert_eq!(peaks(&[0.1, -0.5, 0.25, 0.0], 1), [0.1, 0.5, 0.25, 0.0]);
    assert_eq!(peaks(&[0.1, -0.9, 0.25, 0.5], 2), [0.9, 0.5]);
    // A frame cut short is left out; no channels is taken as one.
    assert_eq!(peaks(&[0.1, 0.2, 0.9], 2), [0.2]);
    assert_eq!(peaks(&[0.5, -0.75], 0), [0.5, 0.75]);
    // More frames than columns: 512 frames, two a column.
    let samples: Vec<f32> = (0..512_u16)
        .map(|index| {
            let magnitude = f32::from(index) / 512.0;
            if index % 3 == 0 {
                -magnitude
            } else {
                magnitude
            }
        })
        .collect();
    let columns = peaks(&samples, 1);
    assert_eq!(columns.len(), PEAKS);
    for (column, peak) in columns.iter().enumerate() {
        let louder = (2 * column + 1) as f32 / 512.0;
        assert_eq!(*peak, louder, "column {column}");
    }
}

#[test]
fn a_sound_is_described_by_its_length_channels_and_rate() {
    assert_eq!(sound_line(1.5, 1, 22_050), "1.50 s · mono · 22050 Hz");
    assert_eq!(sound_line(0.254, 2, 44_100), "0.25 s · stereo · 44100 Hz");
    assert_eq!(sound_line(3.0, 6, 48_000), "3.00 s · 6 channels · 48000 Hz");
}

#[test]
fn a_font_s_size_says_when_it_is_its_glyphs_height() {
    assert_eq!(size_text(16), "size 16 px");
    assert_eq!(size_text(0), "size 0 px");
    assert_eq!(size_text(-10), "size 10 px by its glyphs' height");
    assert_eq!(
        size_text(i32::MIN),
        "size 2147483648 px by its glyphs' height"
    );
}

#[test]
fn a_value_is_compact_json_cut_to_its_most_characters() {
    assert_eq!(
        value_text(&value(r#"{ "a": [1, 2.5], "b": "c" }"#)),
        r#"{"a":[1,2.5],"b":"c"}"#
    );
    let long = Value::String("x".repeat(200));
    assert_eq!(
        value_text(&long),
        format!("\"{}…", "x".repeat(MAX_VALUE - 1))
    );
    // Cut by characters, not bytes.
    let wide = Value::String("é".repeat(200));
    assert_eq!(
        value_text(&wide),
        format!("\"{}…", "é".repeat(MAX_VALUE - 1))
    );
    let fits = Value::String("y".repeat(MAX_VALUE - 2));
    assert_eq!(
        value_text(&fits),
        format!("\"{}\"", "y".repeat(MAX_VALUE - 2))
    );
}

#[test]
fn a_data_file_is_a_line_for_each_value_below_what_holds_it() {
    let lines = Lines::of(&value(
        r#"{ "name": "gem", "tags": ["a", { "b": true }], "empty": {}, "none": [], "n": null }"#,
    ));
    let expected: Vec<(u32, String)> = [
        (0, "{5}"),
        (1, "name: \"gem\""),
        (1, "tags: [2]"),
        (2, "[0]: \"a\""),
        (2, "[1]: {1}"),
        (3, "b: true"),
        (1, "empty: {}"),
        (1, "none: []"),
        (1, "n: null"),
    ]
    .map(|(depth, text)| (depth, text.to_string()))
    .to_vec();
    assert_eq!(
        lines,
        Lines {
            lines: expected,
            more: 0
        }
    );
    assert_eq!(
        Lines::of(&Value::Int(3)),
        Lines {
            lines: vec![(0, "3".to_string())],
            more: 0
        }
    );
}

#[test]
fn a_data_file_keeps_its_first_lines_and_counts_the_rest() {
    let items = MAX_LINES + 5;
    let lines = Lines::of(&Value::Array(vec![Value::Bool(false); items]));
    assert_eq!(lines.lines.len(), MAX_LINES);
    assert_eq!(lines.lines[0], (0, format!("[{items}]")));
    assert_eq!(
        lines.lines[MAX_LINES - 1],
        (1, format!("[{}]: false", MAX_LINES - 2))
    );
    // The array's line and its items: 6 past the most.
    assert_eq!(lines.more, 6);
}

/// The facade's registry of the engine's components.
fn registry() -> TypeRegistry {
    let mut app = App::new(crate::config(&Saved::default()));
    std::mem::take(&mut *app.world_mut().resource_mut::<TypeRegistry>())
}

/// The fields of the prefab of the source `text`, as the file `file`.
fn fields(text: &str, registry: Option<&TypeRegistry>) -> PrefabFields {
    let prefab = prefab::read(&value(text)).expect("a prefab");
    PrefabFields::of("data/prefabs/test.kbj", &prefab, registry)
}

fn row(name: &str, type_name: &str, value: &str, origin: Origin, doc: &str) -> FieldRow {
    FieldRow {
        name: name.to_string(),
        type_name: type_name.to_string(),
        value: value.to_string(),
        origin,
        doc: doc.to_string(),
    }
}

fn component(name: &str, known: bool, rows: Vec<FieldRow>, note: Option<&str>) -> ComponentFields {
    ComponentFields {
        name: name.to_string(),
        known,
        rows,
        note: note.map(str::to_string),
    }
}

const SPRITE_NOT_CHECKED: &str =
    "Not checked: the game reads it with the asset server, to load an atlas.";
const CLIP_NOT_CHECKED: &str = "Checked up to `clip`: the game reads that with the clips (`Clips`), to find a clip by its name.";

#[test]
fn the_sandbox_s_person_is_shown_through_the_engine_s_types() {
    let registry = registry();
    let text = fs::read_to_string(workspace("assets/data/prefabs/person.jsonc")).expect("read");
    let shown = fields(&text, Some(&registry));
    assert_eq!(shown.file, "data/prefabs/test.kbj");
    assert_eq!(shown.extends, None);
    let file = |name, value| row(name, "", value, Origin::File, "");
    let whole = |value| row("value", "", value, Origin::Whole, "");
    assert_eq!(
        shown.components,
        [
            component("Player", true, Vec::new(), None),
            component(
                "Sprite",
                true,
                vec![
                    file("atlas", "\"atlas/sprites.kbj\""),
                    file("sprite", "\"sprites/person\""),
                    file("frame", "0"),
                    file("layer", "1"),
                ],
                Some(SPRITE_NOT_CHECKED)
            ),
            component(
                "Animator",
                true,
                vec![file("clip", "\"sprites/person/stand\"")],
                Some(CLIP_NOT_CHECKED)
            ),
            component("Velocity", true, vec![whole("[0,0]")], None),
            component(
                "Facing",
                true,
                vec![whole("\"Right\"")],
                Some("One of Down, Up, Left, Right.")
            ),
            component(
                "Collider",
                true,
                vec![
                    file("shape", r#"{"Aabb":{"half":[5,3]}}"#),
                    file("offset", "[0,-3]"),
                    file("layer", r#"["People"]"#),
                    file("mask", r#"["World"]"#),
                ],
                Some(
                    "Checked up to `layer[0]`: the game reads that with the game's collision \
                     layer names (`App::collision_layers`)."
                )
            ),
        ]
    );
}

#[test]
fn a_struct_s_fields_are_the_file_s_or_its_default_s_with_their_docs() {
    let registry = registry();
    let shown = fields(
        r#"{ "name": "thing", "extends": "base",
             "components": { "Transform": { "position": [3, 4], "spin": 1 } } }"#,
        Some(&registry),
    );
    assert_eq!(shown.extends.as_deref(), Some("base"));
    let [transform] = shown.components.as_slice() else {
        panic!("one component: {:?}", shown.components);
    };
    assert_eq!(transform.name, "Transform");
    assert!(transform.known);
    assert_eq!(transform.note, None);
    let summary: Vec<(&str, &str, Origin)> = transform
        .rows
        .iter()
        .map(|row| (row.name.as_str(), row.value.as_str(), row.origin))
        .collect();
    assert_eq!(
        summary,
        [
            ("position", "[3,4]", Origin::File),
            ("rotation", "0.0", Origin::Default),
            ("spin", "1", Origin::NotAField),
        ]
    );
    // A member the type lacks is left out of the check, as the game
    // leaves it, with a warning.
    let position = &transform.rows[0];
    assert_eq!(position.type_name, "Vec2");
    assert!(!position.doc.is_empty(), "the field's doc is shown");
    assert_eq!(position.doc, position.doc.trim());
    assert_eq!(transform.rows[2].type_name, "");
}

#[test]
fn a_value_that_does_not_fit_its_type_says_why() {
    let registry = registry();
    let shown = fields(
        r#"{ "name": "thing", "components": {
             "Facing": "Sideways", "Transform": 3, "Velocity": "fast",
             "Parent": { "entity": 1, "offset": "up" } } }"#,
        Some(&registry),
    );
    let notes: Vec<(&str, Option<&str>, &str)> = shown
        .components
        .iter()
        .map(|component| {
            (
                component.name.as_str(),
                component.note.as_deref(),
                component.rows[0].value.as_str(),
            )
        })
        .collect();
    assert_eq!(
        notes,
        [
            (
                "Facing",
                Some(
                    "It does not fit `Facing`: data/prefabs/test.kbj: `Sideways` is not a \
                     `Facing`: it is one of Down, Up, Left, Right."
                ),
                "\"Sideways\""
            ),
            (
                "Transform",
                Some("`Transform` is a struct, but the file gives no object."),
                "3"
            ),
            (
                "Velocity",
                Some(
                    "It does not fit `Velocity`: data/prefabs/test.kbj: expected an array \
                     `[x, y]`, found a string."
                ),
                "\"fast\""
            ),
            (
                "Parent",
                Some(
                    "Checked up to `entity`: the game reads that with the save ids of the \
                     entities, to read an entity."
                ),
                "1"
            ),
        ]
    );
    // A struct's field of the wrong type.
    let shown = fields(
        r#"{ "name": "thing", "components": { "Transform": { "position": "up" } } }"#,
        Some(&registry),
    );
    assert_eq!(
        shown.components[0].note.as_deref(),
        Some(
            "It does not fit `Transform`: data/prefabs/test.kbj: at `position`: expected an \
             array `[x, y]`, found a string."
        )
    );
    assert_eq!(shown.components[0].rows[0].value, "\"up\"");
}

#[test]
fn a_game_s_component_shows_the_file_s_members() {
    let registry = registry();
    let shown = fields(
        r#"{ "name": "thing", "components": { "Gem": {}, "Health": { "max": 12 }, "Tag": "x" } }"#,
        Some(&registry),
    );
    assert_eq!(
        shown.components,
        [
            component("Gem", false, Vec::new(), None),
            component(
                "Health",
                false,
                vec![row("max", "", "12", Origin::File, "")],
                None
            ),
            component(
                "Tag",
                false,
                vec![row("value", "", "\"x\"", Origin::Whole, "")],
                None
            ),
        ]
    );
    // With no registry, the engine's are not known either.
    let shown = fields(
        r#"{ "name": "thing", "components": { "Facing": "Up" } }"#,
        None,
    );
    assert_eq!(
        shown.components,
        [component(
            "Facing",
            false,
            vec![row("value", "", "\"Up\"", Origin::Whole, "")],
            None
        )]
    );
}

/// An LDtk project's file `name` of the codec's tests, with its level
/// files, copied below `assets/levels` of a fresh folder; then the folder.
fn ldtk_project(test: &str, name: &str) -> PathBuf {
    let root = folder(test);
    let levels = root.join("assets/levels");
    fs::create_dir_all(levels.join("external")).expect("a folder");
    let fixtures = workspace("crates/codec/tests/ldtk");
    fs::copy(fixtures.join(name), levels.join(name)).expect("copied");
    for level in ["0000-Level_0.ldtkl", "0001-Level_1.ldtkl"] {
        fs::copy(
            fixtures.join("external").join(level),
            levels.join("external").join(level),
        )
        .expect("copied");
    }
    root
}

fn summary(
    name: &str,
    size: (u32, u32),
    layers: &[&str],
    entities: &[(&str, usize)],
    error: Option<String>,
) -> LevelSummary {
    LevelSummary {
        name: name.to_string(),
        size,
        layers: layers.iter().map(|layer| layer.to_string()).collect(),
        entities: entities
            .iter()
            .map(|(name, count)| (name.to_string(), *count))
            .collect(),
        error,
    }
}

const EXTERNAL_LAYERS: [&str; 4] = [
    "Entities: entities, 2",
    "Collision: IntGrid, 4 × 3 cells, 11 set",
    "Shadows: auto-layer, 1 tiles",
    "Ground: tiles, 6",
];

#[test]
fn the_sandbox_s_level_is_summed_up_by_its_layers_and_entities() {
    let read = levels(&workspace("assets"), "levels/field.ldtk").expect("levels");
    assert_eq!(
        read,
        [summary(
            "Field",
            (1024, 768),
            &[
                "Entities: entities, 27",
                "Walls: tiles, 40",
                "Collision: IntGrid, 64 × 48 cells, 314 set",
                "Ground: tiles, 3072",
            ],
            &[
                ("Gate", 1),
                ("Gem", 8),
                ("Rock", 6),
                ("SavePoint", 2),
                ("Tree", 10)
            ],
            None
        )]
    );
}

#[test]
fn levels_in_files_of_their_own_are_read_from_beside_the_project() {
    let root = ldtk_project("external", "external.ldtk");
    let read = levels(&root.join("assets"), "levels/external.ldtk").expect("levels");
    let entities = [("Rock", 1), ("Tree", 1)];
    assert_eq!(
        read,
        [
            summary("Level_0", (64, 48), &EXTERNAL_LAYERS, &entities, None),
            summary("Level_1", (64, 48), &EXTERNAL_LAYERS, &entities, None),
        ]
    );
    // A level file missing is that level's error.
    let missing = root.join("assets/levels/external/0001-Level_1.ldtkl");
    fs::remove_file(&missing).expect("removed");
    let why = fs::read(&missing).expect_err("missing");
    let read = levels(&root.join("assets"), "levels/external.ldtk").expect("levels");
    assert_eq!(
        read[1],
        summary(
            "Level_1",
            (64, 48),
            &[],
            &[],
            Some(format!(
                "`external/0001-Level_1.ldtkl` cannot be read: {why}"
            ))
        )
    );
    assert_eq!(read[0].error, None);
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_level_file_outside_the_project_s_folder_is_not_read() {
    let root = ldtk_project("escape", "external.ldtk");
    let path = root.join("assets/levels/external.ldtk");
    let text = fs::read_to_string(&path).expect("read");
    let escaped = text
        .replace("external/0000-Level_0.ldtkl", "../0000-Level_0.ldtkl")
        .replace("external/0001-Level_1.ldtkl", "/tmp/0001-Level_1.ldtkl");
    fs::write(&path, escaped).expect("written");
    // Where the first would be, so that a read of it would succeed.
    fs::copy(
        root.join("assets/levels/external/0000-Level_0.ldtkl"),
        root.join("assets/0000-Level_0.ldtkl"),
    )
    .expect("copied");
    let read = levels(&root.join("assets"), "levels/external.ldtk").expect("levels");
    let refused = |file: &str| {
        Some(format!(
            "its level file `{file}` is not below the project's folder"
        ))
    };
    assert_eq!(
        read,
        [
            summary(
                "Level_0",
                (64, 48),
                &[],
                &[],
                refused("../0000-Level_0.ldtkl")
            ),
            summary(
                "Level_1",
                (64, 48),
                &[],
                &[],
                refused("/tmp/0001-Level_1.ldtkl")
            ),
        ]
    );
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn an_ldtk_project_that_cannot_be_read_says_why() {
    let root = folder("bad-ldtk");
    let assets = root.join("assets");
    fs::create_dir_all(assets.join("levels")).expect("a folder");
    let missing = fs::read(assets.join("levels/none.ldtk")).expect_err("missing");
    assert_eq!(
        levels(&assets, "levels/none.ldtk"),
        Err(format!("`levels/none.ldtk` cannot be read: {missing}"))
    );
    fs::write(assets.join("levels/binary.ldtk"), [0xff, 0xfe]).expect("written");
    assert_eq!(
        levels(&assets, "levels/binary.ldtk"),
        Err("`levels/binary.ldtk` is not UTF-8".to_string())
    );
    fs::write(assets.join("levels/broken.ldtk"), "{").expect("written");
    let why = ldtk::parse_project("{", Limits::default()).expect_err("broken");
    assert_eq!(
        levels(&assets, "levels/broken.ldtk"),
        Err(format!("`levels/broken.ldtk` cannot be read: {why}"))
    );
    fs::remove_dir_all(&root).expect("removed");
}

/// A font for tests 12 high, its characters 6 wide.
struct Fixed;

impl TextMetrics for Fixed {
    fn line_height(&self) -> f32 {
        12.0
    }

    fn caret_x(&self, text: &str, byte: usize) -> f32 {
        6.0 * text[..byte].chars().count() as f32
    }
}

const SIZE: UVec2 = UVec2::new(560, 400);

/// The engine of the studio, its server reading the workspace's cooked
/// files as a project's, and the project.
fn engine() -> (App, Project) {
    engine_at(&workspace(""))
}

/// The engine of the studio, its server reading the cooked files of the
/// project at `root`, and the project.
fn engine_at(root: &Path) -> (App, Project) {
    let folder = CookedFolder::default();
    let project = Project::new(root);
    folder.set(Some(project.cooked()));
    let files = StudioFiles::open(&crate::assets(), folder).expect("the studio's files");
    let app = App::new(crate::config(&Saved::default()))
        .insert_resource(AssetServer::with_source(files, OnFailure::Nothing));
    (app, project)
}

/// The preview of the sandbox's asset of `kind` at `path`, which the job
/// `job` cooks, its loads finished.
fn open(app: &App, project: &Project, kind: AssetKind, path: &str, job: &str) -> Preview {
    let world = app.world();
    let mut server = world.resource_mut::<AssetServer>();
    let registry = world.resource::<TypeRegistry>();
    let asset = Asset {
        path: path.to_string(),
        state: Some(State::Fresh),
        reason: None,
        job: Some(job.to_string()),
    };
    let preview = Preview::open(
        kind,
        &asset,
        7,
        &mut Opening {
            project,
            server: &mut server,
            registry: Some(&registry),
        },
    );
    server.finish_all_loads(&mut FinalizeCtx::new());
    preview
}

/// What `preview` draws in an area of [`SIZE`], `dt` after the last frame:
/// each sprite's texture and region, and each text.
fn draw(
    app: &App,
    preview: &mut Preview,
    dt: Duration,
) -> (Vec<(Handle<Texture>, Rect)>, Vec<String>) {
    // The UI's font and white image, by handles far past the server's.
    let mut ui = DebugUi::new(
        Handle::new(GenIndex::new(1_000_000, NonZeroU32::MIN)),
        Fixed,
        Handle::new(GenIndex::new(1_000_001, NonZeroU32::MIN)),
    );
    *ui.style_mut() = theme::style(1.0);
    let style = *ui.style();
    let world = app.world();
    let server = world.resource::<AssetServer>();
    let audio = world.resource::<Audio>();
    let mut list = UiList::new();
    let mut input = DebugInput::new();
    let mut frame = ui.frame(&mut input, SIZE, SIZE);
    frame.area(
        "Main",
        Rect::from_min_size(Vec2::ZERO, SIZE.as_vec2()),
        8.0,
        |ui| {
            preview.show(ui, &style, &server, &audio, dt);
        },
    );
    frame.finish(&mut list);
    let mut images = Vec::new();
    let mut texts = Vec::new();
    for (draw, _) in list.iter() {
        match draw {
            UiDraw::Sprite(sprite) => images.push((sprite.texture, sprite.uv)),
            UiDraw::Text(_, text) => texts.push(text.to_string()),
            _ => {}
        }
    }
    (images, texts)
}

#[test]
fn a_sprite_is_drawn_from_its_page_and_plays_its_clips() {
    let (app, project) = engine();
    let mut preview = open(
        &app,
        &project,
        AssetKind::Sprite,
        "sprites/person.json",
        "atlas/sprites",
    );
    assert_eq!(
        (preview.kind, preview.path.as_str(), preview.run),
        (AssetKind::Sprite, "sprites/person.json", 7)
    );
    let Content::Image(image) = &preview.content else {
        panic!("not an image");
    };
    assert_eq!(image.atlas, "atlas/sprites.kbj");
    assert_eq!(image.sprite.name(), "sprites/person");
    // Its frames are on the first page, not the tile set's.
    let [Some((texture, page)), None] = image.pages.as_slice() else {
        panic!("the first of two pages: {:?}", image.pages);
    };
    let texture = *texture;
    assert_eq!(page, "atlas/sprites_0.qoi");
    decoded(&app, texture, ".project/atlas/sprites_0.qoi");
    let clip = image.sprite.clips()[0].clone();
    let first = image
        .sprite
        .frame(clip_frame(&clip, Duration::ZERO))
        .expect("a frame")
        .uv();

    let (images, texts) = draw(&app, &mut preview, Duration::ZERO);
    assert!(
        texts
            .iter()
            .any(|text| text.eq_ignore_ascii_case("Sprites")),
        "{texts:?}"
    );
    assert!(texts.iter().any(|text| text == "sprites/person.json"));
    assert!(
        texts
            .iter()
            .any(|text| text.ends_with(" · in `atlas/sprites.kbj`")),
        "{texts:?}"
    );
    assert!(images.contains(&(texture, first)), "{images:?}");
    assert!(
        texts
            .iter()
            .any(|text| text == "Frame 1 of 5 · 100 ms, looping")
    );
    // Its clip `walk`, frames 1 to 4 of 100 ms each, 250 ms in.
    let Content::Image(image) = &mut preview.content else {
        panic!("not an image");
    };
    assert_eq!(image.sprite.clips()[1].name(), "walk");
    image.clip = 1;
    image.time = Duration::ZERO;
    let (images, texts) = draw(&app, &mut preview, ms(250));
    assert!(images.contains(&(texture, image_frame_uv(&preview, 3))));
    assert!(
        texts
            .iter()
            .any(|text| text == "Frame 4 of 5 · 400 ms, looping"),
        "{texts:?}"
    );
    // And 200 ms more, round to its first.
    let (images, _) = draw(&app, &mut preview, ms(200));
    assert!(images.contains(&(texture, image_frame_uv(&preview, 1))));
}

/// Checks that the server read `texture` from `path` and decoded it, and
/// failed only to make it: a test has no GPU to make it on.
fn decoded(app: &App, texture: Handle<Texture>, path: &str) {
    let server = app.world().resource::<AssetServer>();
    assert_eq!(server.path(texture), Some(path));
    assert_eq!(server.state(texture), Some(LoadState::Failed));
    assert!(
        matches!(
            server.error(texture),
            // `type_name`'s, which Rust does not fix.
            Some(AssetError::MissingContext(name)) if name.ends_with("::Device")
        ),
        "{:?}",
        server.error(texture)
    );
}

/// The region of frame `index` of the image's sprite.
fn image_frame_uv(preview: &Preview, index: usize) -> Rect {
    let Content::Image(image) = &preview.content else {
        panic!("not an image");
    };
    image.sprite.frame(index).expect("a frame").uv()
}

#[test]
fn a_tile_set_is_drawn_whole_with_its_tile_size() {
    let (app, project) = engine();
    let mut preview = open(
        &app,
        &project,
        AssetKind::TileSet,
        "sprites/tiles.png",
        "atlas/sprites",
    );
    let Content::Image(image) = &preview.content else {
        panic!("not an image");
    };
    assert_eq!(image.sprite.tile_size(), Some(UVec2::new(16, 16)));
    let pages: Vec<&str> = image
        .pages
        .iter()
        .flatten()
        .map(|(_, path)| path.as_str())
        .collect();
    assert_eq!(pages, ["atlas/sprites/tiles.tiles.qoi"]);
    let (texture, _) = image.pages.iter().flatten().next().expect("a page");
    let texture = *texture;
    decoded(&app, texture, ".project/atlas/sprites/tiles.tiles.qoi");
    let (images, texts) = draw(&app, &mut preview, Duration::ZERO);
    // The whole page, once.
    assert_eq!(
        images.iter().filter(|(drawn, _)| *drawn == texture).count(),
        1
    );
    // The image of 128 × 64 is 8 tiles across and 4 down.
    for line in [
        "128 × 64 px · frames 1 · in `atlas/sprites.kbj`",
        "Tiles 16 × 16 px · 8 across, 4 down",
    ] {
        assert!(texts.iter().any(|text| text == line), "{line}: {texts:?}");
    }
}

#[test]
fn a_font_is_drawn_in_its_own_glyphs() {
    let (app, project) = engine();
    let mut preview = open(
        &app,
        &project,
        AssetKind::Font,
        "fonts/menu.fnt",
        "atlas/fonts",
    );
    let Content::Font(sample) = &preview.content else {
        panic!("not a font");
    };
    let [Some((texture, page))] = sample.pages.as_slice() else {
        panic!("one page: {:?}", sample.pages);
    };
    let texture = *texture;
    assert_eq!(page, "atlas/fonts_0.qoi");
    decoded(&app, texture, ".project/atlas/fonts_0.qoi");
    let (images, _) = draw(&app, &mut preview, Duration::ZERO);
    let glyphs = images.iter().filter(|(drawn, _)| *drawn == texture).count();
    // Every character of the sample but its spaces has a glyph.
    let inked: usize = SAMPLE
        .iter()
        .map(|line| line.chars().filter(|c| *c != ' ').count())
        .sum();
    assert_eq!(glyphs, inked);
}

#[test]
fn a_sound_is_loaded_and_its_waveform_drawn() {
    let (app, project) = engine();
    let mut preview = open(
        &app,
        &project,
        AssetKind::Sound,
        "audio/sfx/gem.wav",
        "audio/sfx/gem",
    );
    let Content::Sound(sounding) = &preview.content else {
        panic!("not a sound");
    };
    assert_eq!(sounding.file, "audio/sfx/gem.kpcm");
    let (_, texts) = draw(&app, &mut preview, Duration::ZERO);
    let Content::Sound(sounding) = &preview.content else {
        panic!("not a sound");
    };
    assert!(!sounding.peaks.is_empty(), "{texts:?}");
    assert!(texts.iter().any(|text| text.ends_with(" Hz")), "{texts:?}");
}

#[test]
fn prefabs_data_music_and_levels_are_read_from_the_cook_s_files() {
    let (app, project) = engine();
    let prefab = open(
        &app,
        &project,
        AssetKind::Prefab,
        "data/prefabs/gem.jsonc",
        "data/prefabs/gem",
    );
    let Content::Prefab(fields) = &prefab.content else {
        panic!("not a prefab");
    };
    assert_eq!(fields.file, "data/prefabs/gem.kbj");
    let names: Vec<&str> = fields
        .components
        .iter()
        .map(|component| component.name.as_str())
        .collect();
    assert_eq!(names, ["Sprite", "Animator", "Collider", "Gem"]);

    // A data file's values are its source's.
    let data = open(
        &app,
        &project,
        AssetKind::Data,
        "data/input/prompts.jsonc",
        "data/input/prompts",
    );
    let source = fs::read_to_string(workspace("assets/data/input/prompts.jsonc")).expect("read");
    let Content::Data(lines) = &data.content else {
        panic!("not a data file");
    };
    assert_eq!(*lines, Lines::of(&value(&source)));
    assert!(lines.lines.len() > 1);

    let mut music = open(
        &app,
        &project,
        AssetKind::Music,
        "audio/music/north.wav",
        "audio/music/north",
    );
    let Content::Music(playing) = &music.content else {
        panic!("not music");
    };
    assert_eq!(playing.file, "audio/music/north.qoa");
    let (_, texts) = draw(&app, &mut music, Duration::ZERO);
    assert!(texts.iter().any(|text| text.ends_with(" Hz")), "{texts:?}");

    let level = open(
        &app,
        &project,
        AssetKind::Project,
        "levels/field.ldtk",
        "ldtk/levels/field",
    );
    let Content::Levels(read) = &level.content else {
        panic!("not levels");
    };
    assert_eq!(
        *read,
        levels(&project.assets(), "levels/field.ldtk").expect("levels")
    );
}

/// The preview of `asset`, of `kind`.
fn open_asset(app: &App, project: &Project, kind: AssetKind, asset: &Asset) -> Preview {
    let world = app.world();
    let mut server = world.resource_mut::<AssetServer>();
    Preview::open(
        kind,
        asset,
        0,
        &mut Opening {
            project,
            server: &mut server,
            registry: None,
        },
    )
}

#[test]
fn a_file_the_cook_leaves_out_says_why() {
    let (app, project) = engine();
    let asset = Asset {
        path: "notes.txt".to_string(),
        state: None,
        reason: Some("no pipeline cooks it".to_string()),
        job: None,
    };
    let mut preview = open_asset(&app, &project, AssetKind::NotCooked, &asset);
    assert!(
        matches!(&preview.content, Content::NotCooked(reason) if reason == "no pipeline cooks it")
    );
    let (_, texts) = draw(&app, &mut preview, Duration::ZERO);
    assert!(
        texts
            .iter()
            .any(|text| text == "The cook leaves it out: no pipeline cooks it."),
        "{texts:?}"
    );
}

/// What the preview of the asset of `kind` at `path`, which the job `job`
/// cooks, says is wrong.
fn failed(kind: AssetKind, path: &str, job: Option<&str>) -> String {
    let (app, project) = engine();
    let asset = Asset {
        path: path.to_string(),
        state: Some(State::Fresh),
        reason: None,
        job: job.map(str::to_string),
    };
    let mut preview = open_asset(&app, &project, kind, &asset);
    let Content::Failed(why) = &preview.content else {
        panic!("{path} is previewed");
    };
    let why = why.clone();
    let (_, texts) = draw(&app, &mut preview, Duration::ZERO);
    let line = format!("It cannot be previewed: {why}.");
    assert!(texts.contains(&line), "{line}: {texts:?}");
    why
}

#[test]
fn a_preview_that_cannot_be_made_says_why() {
    assert_eq!(
        failed(AssetKind::Sprite, "sprites/person.json", None),
        "the cook names no job for it"
    );
    assert_eq!(
        failed(
            AssetKind::Sprite,
            "sprites/ghost.png",
            Some("atlas/sprites")
        ),
        "the atlas `atlas/sprites.kbj` has no sprite `sprites/ghost`"
    );
    let (app, project) = engine();
    let missing = app
        .world()
        .resource_mut::<AssetServer>()
        .load_now_in::<Atlas>(
            ".project/atlas/none.kbj",
            Scope::Transient,
            &mut FinalizeCtx::new(),
        )
        .expect_err("not there");
    assert_eq!(
        failed(AssetKind::TileSet, "sprites/none.png", Some("atlas/none")),
        format!("the atlas `atlas/none.kbj` cannot be loaded: {missing}")
    );
    let missing = fs::read(project.cooked().join("data/prefabs/none.kbj")).expect_err("not there");
    assert_eq!(
        failed(
            AssetKind::Prefab,
            "data/prefabs/none.jsonc",
            Some("data/prefabs/none")
        ),
        format!("`data/prefabs/none.kbj` cannot be read: {missing}")
    );
}

#[test]
fn a_cooked_file_that_cannot_be_read_says_why() {
    let root = folder("not-kbj");
    let project = Project::new(&root);
    fs::create_dir_all(project.cooked().join("data/prefabs")).expect("a folder");
    fs::write(project.cooked().join("data/broken.kbj"), b"not KBJ").expect("written");
    fs::write(project.cooked().join("data/prefabs/odd.kbj"), b"not KBJ").expect("written");
    let not_kbj = kbj::decode(b"not KBJ", Limits::default()).expect_err("not KBJ");
    let (app, project) = engine_at(&root);
    for (kind, path, job) in [
        (AssetKind::Data, "data/broken.jsonc", "data/broken"),
        (
            AssetKind::Prefab,
            "data/prefabs/odd.jsonc",
            "data/prefabs/odd",
        ),
    ] {
        let asset = Asset {
            path: path.to_string(),
            state: Some(State::Fresh),
            reason: None,
            job: Some(job.to_string()),
        };
        let preview = open_asset(&app, &project, kind, &asset);
        let expected = format!("`{job}.kbj` cannot be read: {not_kbj}");
        assert!(
            matches!(&preview.content, Content::Failed(why) if *why == expected),
            "{path}"
        );
    }
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn stopping_a_preview_stops_what_it_plays() {
    let (app, project) = engine();
    let mut sound = open(
        &app,
        &project,
        AssetKind::Sound,
        "audio/sfx/step.wav",
        "audio/sfx/step",
    );
    let mut music = open(
        &app,
        &project,
        AssetKind::Music,
        "audio/music/south.wav",
        "audio/music/south",
    );
    let world = app.world();
    let server = world.resource::<AssetServer>();
    let audio = world.resource::<Audio>();
    let Content::Sound(sounding) = &mut sound.content else {
        panic!("not a sound");
    };
    let loaded = server.get(sounding.sound).expect("the sound is loaded");
    sounding.voice = Some(audio.play_sound(loaded, PlayParams::default()));
    sound.stop(&audio);
    assert!(matches!(&sound.content, Content::Sound(sounding) if sounding.voice.is_none()));
    let Content::Music(playing) = &mut music.content else {
        panic!("not music");
    };
    let loaded = server.get(playing.music).expect("the music is loaded");
    audio.play_track(loaded, 0);
    playing.playing = true;
    music.stop(&audio);
    assert!(matches!(&music.content, Content::Music(playing) if !playing.playing));
}
