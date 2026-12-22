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

//! Data files: each JSONC file below `data/` cooks to KBJ at its path, a
//! job of its own.

use std::fs;

use nadir_codec::emitter::{self, ErrorKind};
use nadir_codec::{CodecError, Limits, json, kbj, ui_style};
use nadir_cook::{CookError, Counts};

use crate::common::{cook, dir, files, jobs, names, plain, write};

const SWORD: &str = r#"// A sword, as a prefab or an item table might give it.
{
  "name": "Sword",
  "damage": [3, 5],   // a range
  "weight": 1.5,
  "tags": ["blade", "iron",],
  /* nothing else */
}
"#;

#[test]
fn data_files_below_data_cook_to_kbj_at_their_paths() {
    let root = dir("data");
    let (source, out) = (root.join("source"), root.join("out"));
    write(&source, "data/Items/Sword.jsonc", SWORD);
    write(&source, "data/settings.jsonc", r#"{ "volume": 0.8 }"#);
    write(&source, "sprites/notes.jsonc", r#"{ "not": "data" }"#);
    write(&source, "sprites/rock.png", plain(2, 2, [1, 2, 3, 255]));
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [
            ("atlas/sprites".to_string(), true),
            ("data/items/sword".to_string(), true),
            ("data/settings".to_string(), true),
        ]
    );
    assert_eq!(report.jobs[1].counts, Some(Counts::Data));
    let skipped: Vec<&str> = report
        .skipped
        .iter()
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(skipped, ["sprites/notes.jsonc"]);
    // The same value, its members in their order, comments gone.
    let bytes = fs::read(out.join("data/items/sword.kbj")).expect("the cooked file");
    assert_eq!(
        kbj::decode(&bytes, Limits::default()).expect("KBJ"),
        json::parse(SWORD, Limits::default()).expect("JSONC")
    );
    assert!(names(&out).contains(&"data/settings.kbj".to_string()));
}

#[test]
fn data_jobs_go_by_name_and_their_outputs_may_not_collide() {
    let root = dir("data_names");
    let (source, out) = (root.join("source"), root.join("out"));
    for path in ["data/Zeta/a.jsonc", "data/alpha/b.jsonc", "data/Beta.jsonc"] {
        write(&source, path, "{}");
    }
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [
            ("data/alpha/b".to_string(), true),
            ("data/beta".to_string(), true),
            ("data/zeta/a".to_string(), true),
        ]
    );
    // A file and a folder of one name: refused before anything is written.
    let root = dir("data_collision");
    let (source, out) = (root.join("source"), root.join("out"));
    write(&source, "data/x.jsonc", "{}");
    write(&source, "data/x.kbj/y.jsonc", "{}");
    assert!(matches!(
        cook(&source, &out),
        Err(CookError::OutputCollision { first, second })
            if first == "data/x.kbj" && second == "data/x.kbj"
    ));
    assert!(!out.exists(), "nothing written");
}

#[test]
fn a_data_file_that_is_not_jsonc_is_named() {
    let root = dir("data_bad");
    let source = root.join("source");
    write(&source, "data/broken.jsonc", r#"{ "a": 1 "b": 2 }"#);
    assert!(matches!(
        cook(&source, &root.join("out")),
        Err(CookError::Decode { path, error: nadir_codec::CodecError::Json { line: 1, .. } })
            if path == "data/broken.jsonc"
    ));
    write(&source, "data/broken.jsonc", b"\xff\xfe{}");
    assert!(matches!(
        cook(&source, &root.join("out")),
        Err(CookError::Config { path, reason }) if path == "data/broken.jsonc" && reason == "it is not UTF-8"
    ));
}

#[test]
fn each_data_file_is_cooked_again_alone_and_the_cook_owns_the_data_folder() {
    let root = dir("data_changed");
    let (source, out) = (root.join("source"), root.join("out"));
    write(&source, "data/a.jsonc", "[1]");
    write(&source, "data/b.jsonc", "[2]");
    cook(&source, &out).expect("a cook");
    let first = files(&out);
    assert_eq!(
        jobs(&cook(&source, &out).expect("a cook")),
        [("data/a".to_string(), false), ("data/b".to_string(), false)]
    );
    assert_eq!(files(&out), first);
    write(&source, "data/b.jsonc", "[2, 3]");
    assert_eq!(
        jobs(&cook(&source, &out).expect("a cook")),
        [("data/a".to_string(), false), ("data/b".to_string(), true)]
    );
    // A file no job wrote, and a removed source's output, go.
    write(&out, "data/stray.kbj", "stray");
    write(&out, "elsewhere/kept.txt", "not the cook's");
    fs::remove_file(source.join("data/a.jsonc")).expect("remove a source");
    cook(&source, &out).expect("a cook");
    assert_eq!(
        names(&out),
        [
            ".cache.kbj",
            "data/b.kbj",
            "elsewhere/kept.txt",
            "game.kpak"
        ]
    );
    let clean = root.join("clean");
    cook(&source, &clean).expect("a cook");
    assert_eq!(
        files(&out)
            .into_iter()
            .filter(|(name, _)| name != "elsewhere/kept.txt")
            .collect::<Vec<_>>(),
        files(&clean)
    );
}

/// A particle emitter, as `data/particles/spark.jsonc` might give it.
const SPARK: &str = r##"// Sparks off a hit.
{ "capacity": 400, "rate": 60, "bursts": [{ "at": 0, "count": 30 }],
  "lifetime": [0.4, 0.8], "speed": [40, 120], "spread": [-0.5, 0.5],
  "scale": [[0, 1], [1, 0]], "color": [[0, "#ffd040"], [1, "#ff400000"]],
  "clip": "effects/spark", "blend": "additive", "layer": 5 }
"##;

#[test]
fn particle_emitters_are_checked_and_cook_to_kbj() {
    let root = dir("data_particles");
    let (source, out) = (root.join("source"), root.join("out"));
    write(&source, "data/particles/spark.jsonc", SPARK);
    write(&source, "data/particles/ships/Engine.jsonc", SPARK);
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [
            ("data/particles/ships/engine".to_string(), true),
            ("data/particles/spark".to_string(), true),
        ]
    );
    let source_def =
        emitter::read(&json::parse(SPARK, Limits::default()).expect("JSONC")).expect("an emitter");
    for path in [
        "data/particles/spark.kbj",
        "data/particles/ships/engine.kbj",
    ] {
        let bytes = fs::read(out.join(path)).expect("the cooked file");
        let def = emitter::parse(&bytes, Limits::default()).expect("an emitter the game reads");
        assert_eq!(def, source_def, "{path}");
    }
}

#[test]
fn a_malformed_emitter_fails_the_cook_with_its_file_and_field() {
    let root = dir("data_particles_bad");
    let source = root.join("source");
    let cases = [
        (
            SPARK.replace(r#""lifetime": [0.4, 0.8]"#, r#""lifetime": [0.4, -1]"#),
            "lifetime[1]",
            ErrorKind::OutOfRange {
                expected: "a number above 0",
            },
        ),
        (
            SPARK.replace(r#""count": 30"#, r#""count": 401"#),
            "bursts[0].count",
            ErrorKind::OutOfRange {
                expected: "1 to the capacity",
            },
        ),
        (
            SPARK.replace(r#""blend": "additive""#, r#""blend": "screen""#),
            "blend",
            ErrorKind::BadBlend,
        ),
        (
            SPARK.replace(r#""clip": "effects/spark", "#, ""),
            "",
            ErrorKind::MissingMember { name: "clip" },
        ),
    ];
    for (text, at, kind) in cases {
        write(&source, "data/particles/ships/engine.jsonc", &text);
        let error = cook(&source, &root.join("out")).expect_err("a malformed emitter");
        let shown = error.to_string();
        match error {
            CookError::Decode {
                path,
                error:
                    CodecError::Emitter {
                        at: found,
                        kind: why,
                    },
            } => {
                assert_eq!(
                    (path.as_str(), found.as_str(), why),
                    ("data/particles/ships/engine.jsonc", at, kind.clone())
                );
            }
            other => panic!("expected the emitter's error, got {other:?}"),
        }
        assert!(
            shown.starts_with("`data/particles/ships/engine.jsonc`: emitter error"),
            "{shown}"
        );
        assert!(shown.contains(&kind.to_string()), "{shown}");
    }
    // The same JSONC elsewhere below `data/` is data, not checked.
    let root = dir("data_particles_elsewhere");
    let source = root.join("source");
    write(
        &source,
        "data/notes/engine.jsonc",
        r#"{ "lifetime": [0.4, -1] }"#,
    );
    write(&source, "data/particles.jsonc", r#"{ "rate": -1 }"#);
    cook(&source, &root.join("out")).expect("plain data");
}

/// A UI style, as `data/ui/menu.jsonc` might give it.
const STYLE: &str = r##"// The menus' look.
{ "font": "atlas/fonts/menu.font.kbj", "atlas": "atlas/fonts.kbj", "white": "fonts/white",
  "panel": { "sprite": "fonts/panel", "border": [4, 4, 4, 4] },
  "row": 14, "colors": { "panel": "#0e121ee8", "accent": "#f0c850" } }
"##;

#[test]
fn ui_styles_are_checked_and_cook_to_kbj() {
    let root = dir("data_ui");
    let (source, out) = (root.join("source"), root.join("out"));
    write(&source, "data/ui/menu.jsonc", STYLE);
    write(&source, "data/ui/ships/Refit.jsonc", STYLE);
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [
            ("data/ui/menu".to_string(), true),
            ("data/ui/ships/refit".to_string(), true),
        ]
    );
    let source_def =
        ui_style::read(&json::parse(STYLE, Limits::default()).expect("JSONC")).expect("a style");
    for path in ["data/ui/menu.kbj", "data/ui/ships/refit.kbj"] {
        let bytes = fs::read(out.join(path)).expect("the cooked file");
        let def = ui_style::parse(&bytes, Limits::default()).expect("a style the game reads");
        assert_eq!(def, source_def, "{path}");
    }
}

#[test]
fn a_malformed_ui_style_fails_the_cook_with_its_file_and_field() {
    let root = dir("data_ui_bad");
    let source = root.join("source");
    let cases = [
        (
            STYLE.replace("#f0c850", "gold"),
            "colors.accent",
            ui_style::ErrorKind::BadColor,
        ),
        (
            STYLE.replace("[4, 4, 4, 4]", "[4, 4, -4, 4]"),
            "panel.border[2]",
            ui_style::ErrorKind::OutOfRange {
                expected: "0 to 4,096",
            },
        ),
        (
            STYLE.replace(r#""row": 14"#, r#""rows": 14"#),
            "",
            ui_style::ErrorKind::UnknownMember {
                name: "rows".to_string(),
            },
        ),
        (
            STYLE.replace(r#""white": "fonts/white","#, ""),
            "",
            ui_style::ErrorKind::MissingMember { name: "white" },
        ),
    ];
    for (text, at, kind) in cases {
        write(&source, "data/ui/ships/refit.jsonc", &text);
        let error = cook(&source, &root.join("out")).expect_err("a malformed style");
        assert_eq!(
            error.to_string(),
            match at {
                "" => format!("`data/ui/ships/refit.jsonc`: UI style error in the file: {kind}"),
                _ => format!("`data/ui/ships/refit.jsonc`: UI style error at `{at}`: {kind}"),
            }
        );
        match error {
            CookError::Decode {
                path,
                error:
                    CodecError::UiStyle {
                        at: found,
                        kind: why,
                    },
            } => assert_eq!(
                (path.as_str(), found.as_str(), why),
                ("data/ui/ships/refit.jsonc", at, kind)
            ),
            other => panic!("expected the style's error, got {other:?}"),
        }
    }
    // The same JSONC elsewhere below `data/` is data, not checked.
    let root = dir("data_ui_elsewhere");
    let source = root.join("source");
    write(&source, "data/notes/menu.jsonc", r#"{ "row": -1 }"#);
    write(&source, "data/ui.jsonc", r#"{ "row": -1 }"#);
    cook(&source, &root.join("out")).expect("plain data");
}
