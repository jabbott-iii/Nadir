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

//! The workspace's own `assets/`, which the sandbox draws and plays: each
//! frame the cook packs is its PNG's cell, pixel for pixel, each sprite's
//! clips are its Aseprite export's tags, and the atlas file is one the
//! game's reader takes; the field's LDtk project cooks to its level file,
//! and its prefabs to theirs; its sounds, mono at 48 kHz, are not
//! resampled. The sandbox's tests check the level against its map.
//!
//! And the fleet game's tables, `games/fleet/assets/data/`: each reference
//! from one to another is checked (roadmap M17.6). The fleet's tests check
//! what the game makes of them.

use std::fs;
use std::path::Path;

use nadir_codec::cook_report::{Kind, Role};
use nadir_codec::json::Value;
use nadir_codec::{Limits, atlas, kpcm, level, pcm, png, prefab, qoa, wav};
use nadir_cook::{Counts, JobState, SoundEncoding};

use crate::common::{
    clips, cook, dir, files, frame_pixels, frames, int, kbj, qoi as read_qoi, round_trip, sprite,
    write,
};

fn assets() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"))
}

/// The source image `sprites/<name>.png`.
fn source(name: &str) -> png::Image {
    let bytes = fs::read(assets().join(format!("sprites/{name}.png"))).expect("the sprite's PNG");
    png::decode(&bytes, Limits::default()).expect("a PNG")
}

/// The pixel at `(x, y)` of a PNG.
fn pixel(image: &png::Image, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    image.pixels[at..at + 4].try_into().expect("4 bytes")
}

/// The pixels of `image` in the rectangle given.
fn crop(image: &png::Image, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
    let mut pixels = Vec::new();
    for row in y..y + h {
        for column in x..x + w {
            pixels.extend_from_slice(&pixel(image, column, row));
        }
    }
    pixels
}

#[test]
fn the_sandbox_s_sprites_cook_to_their_sources_pixels() {
    let out = dir("workspace");
    let report = cook(assets(), &out).expect("a cook");
    let names: Vec<&str> = report.jobs.iter().map(|job| job.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "atlas/fonts",
            "atlas/sprites",
            "audio/ambience/pond",
            "audio/music/north",
            "audio/music/south",
            "audio/sfx/caught",
            "audio/sfx/gate",
            "audio/sfx/gem",
            "audio/sfx/saved",
            "audio/sfx/step",
            "audio/sfx/win",
            "data/input/prompts",
            "data/prefabs/gate",
            "data/prefabs/gem",
            "data/prefabs/person",
            "data/prefabs/rock",
            "data/prefabs/save_point",
            "data/prefabs/tree",
            "data/ui/menu",
            "ldtk/levels/field"
        ]
    );
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let counts = |name: &str| {
        report
            .jobs
            .iter()
            .find(|job| job.name == name)
            .unwrap_or_else(|| panic!("the job {name}"))
            .counts
    };

    // The field: one level, which the game's reader takes, whose 27
    // entities are its 16 trees and rocks, its eight gems, its two save
    // points and its gate; and its prefabs, which the prefab reader takes.
    assert_eq!(
        counts("ldtk/levels/field"),
        Some(Counts::Levels {
            levels: 1,
            entities: 27
        })
    );
    let field = fs::read(out.join("levels/field.klvl")).expect("the field's level file");
    let field = level::parse(&field, Limits::default()).expect("a level the game reads");
    assert_eq!(field.size, [1024, 768]);
    for name in ["gate", "gem", "person", "rock", "save_point", "tree"] {
        let path = format!("data/prefabs/{name}.kbj");
        let bytes = fs::read(out.join(&path)).expect("the prefab file");
        let file = prefab::parse(&bytes, Limits::default()).expect("a prefab the game reads");
        assert_eq!(file.name, name);
    }

    // The game's reader takes it.
    let bytes = fs::read(out.join("atlas/sprites.kbj")).expect("the atlas file");
    let parsed = atlas::parse(&bytes, Limits::default()).expect("an atlas the game reads");
    let names: Vec<&str> = parsed
        .sprites
        .iter()
        .map(|sprite| sprite.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "sprites/gate",
            "sprites/gem",
            "sprites/grass",
            "sprites/person",
            "sprites/rock",
            "sprites/save_point",
            "sprites/tiles",
            "sprites/tree"
        ]
    );

    let atlas = kbj(&out, "atlas/sprites.kbj");
    for page in atlas.get("pages").and_then(Value::as_array).expect("pages") {
        let image = read_qoi(
            &out,
            page.get("path").and_then(Value::as_str).expect("a path"),
        );
        assert_eq!(
            (int(page, "w"), int(page, "h")),
            (image.header.width, image.header.height)
        );
    }

    // The tile set, whole.
    let tiles = &frames(sprite(&atlas, "sprites/tiles"))[0];
    assert_eq!(frame_pixels(&out, &atlas, tiles).2, source("tiles").pixels);

    // Every other frame: its cell's pixels in its trimmed rectangle, and
    // nothing the cell shows outside it.
    for (name, frame_width) in [
        ("person", 12),
        ("tree", 24),
        ("rock", 16),
        ("grass", 32),
        ("gem", 12),
        ("gate", 32),
        ("save_point", 16),
    ] {
        let source = source(name);
        for (index, frame) in frames(sprite(&atlas, &format!("sprites/{name}")))
            .iter()
            .enumerate()
        {
            let cell_x = index as u32 * frame_width;
            let (ox, oy, w, h) = (
                int(frame, "ox"),
                int(frame, "oy"),
                int(frame, "w"),
                int(frame, "h"),
            );
            assert_eq!(
                (int(frame, "sw"), int(frame, "sh")),
                (frame_width, source.height)
            );
            let (_, _, cooked) = frame_pixels(&out, &atlas, frame);
            assert_eq!(
                cooked,
                crop(&source, cell_x + ox, oy, w, h),
                "{name} frame {index}"
            );
            for y in 0..source.height {
                for x in cell_x..cell_x + frame_width {
                    let inside =
                        (cell_x + ox..cell_x + ox + w).contains(&x) && (oy..oy + h).contains(&y);
                    if !inside {
                        assert_eq!(
                            pixel(&source, x, y)[3],
                            0,
                            "{name} ({x}, {y}) was trimmed away"
                        );
                    }
                }
            }
        }
    }
    // The person's five frames of 12 × 20, from their Aseprite export,
    // trimmed: the standing frame and every other step are 10 wide, a pixel
    // in.
    let person = frames(sprite(&atlas, "sprites/person"));
    assert_eq!(person.len(), 5);
    let placed: Vec<[u32; 4]> = person
        .iter()
        .map(|frame| ["w", "h", "ox", "oy"].map(|key| int(frame, key)))
        .collect();
    assert_eq!(
        placed,
        [
            [10, 20, 1, 0],
            [12, 20, 0, 0],
            [10, 20, 1, 0],
            [12, 20, 0, 0],
            [10, 20, 1, 0]
        ]
    );
    // Its clips, the export's tags: standing, and the walk of four frames,
    // each 100 ms, looping.
    let person = parsed
        .sprites
        .iter()
        .find(|sprite| sprite.name == "sprites/person")
        .expect("the person");
    let clips = clips(person);
    assert_eq!(
        clips,
        [
            ("stand", true, vec![(0, 100)]),
            ("walk", true, vec![(1, 100), (2, 100), (3, 100), (4, 100)])
        ]
    );
    // The field's gem, gate and save point, from games/sandbox/make_sprites.py:
    // the gem's shine and the save point's glow loop; the gate's opening
    // plays once, from closed to open. The cook sorts each sprite's clips by
    // name. No other sprite has clips.
    let clips_of = |name: &str| {
        crate::common::clips(
            parsed
                .sprites
                .iter()
                .find(|sprite| sprite.name == name)
                .unwrap_or_else(|| panic!("the sprite {name}")),
        )
    };
    assert_eq!(
        clips_of("sprites/gem"),
        [("shine", true, vec![(0, 150), (1, 150), (2, 150), (3, 150)])]
    );
    assert_eq!(
        clips_of("sprites/gate"),
        [
            ("closed", true, vec![(0, 100)]),
            ("open", true, vec![(3, 100)]),
            (
                "opening",
                false,
                vec![(0, 100), (1, 100), (2, 100), (3, 100)]
            )
        ]
    );
    assert_eq!(
        clips_of("sprites/save_point"),
        [("glow", true, vec![(0, 200), (1, 200), (2, 200), (3, 200)])]
    );
    for name in [
        "sprites/grass",
        "sprites/rock",
        "sprites/tiles",
        "sprites/tree",
    ] {
        assert_eq!(clips_of(name), [], "{name}");
    }
    // The tree and the rock are trimmed.
    let tree = &frames(sprite(&atlas, "sprites/tree"))[0];
    assert_eq!((int(tree, "h"), int(tree, "oy")), (44, 4));

    // The sounds, made by games/sandbox/make_sounds.py at the rate the cook
    // cooks to: the step, the field's five, and the pond's water as sound
    // files, sample for sample, and the two tunes as music, QOA, which the
    // game's reader takes.
    for (job, length, file) in [
        ("audio/ambience/pond", 192_000, "audio/ambience/pond.kpcm"),
        ("audio/music/north", 384_000, "audio/music/north.qoa"),
        ("audio/music/south", 384_000, "audio/music/south.qoa"),
        ("audio/sfx/caught", 48_000, "audio/sfx/caught.kpcm"),
        ("audio/sfx/gate", 43_200, "audio/sfx/gate.kpcm"),
        ("audio/sfx/gem", 33_600, "audio/sfx/gem.kpcm"),
        ("audio/sfx/saved", 52_800, "audio/sfx/saved.kpcm"),
        ("audio/sfx/step", 3840, "audio/sfx/step.kpcm"),
        ("audio/sfx/win", 96_000, "audio/sfx/win.kpcm"),
    ] {
        let source = fs::read(assets().join(format!("{job}.wav"))).expect("the sound's WAV");
        let source = wav::decode(&source, Limits::default()).expect("a WAV");
        assert_eq!((source.channels, source.sample_rate), (1, 48_000), "{job}");
        let encoding = if file.ends_with(".qoa") {
            SoundEncoding::Qoa
        } else {
            SoundEncoding::Pcm16
        };
        assert_eq!(
            counts(job),
            Some(Counts::Sound {
                encoding,
                frames: length,
                sample_rate: 48_000
            }),
            "{job}"
        );
        let bytes = fs::read(out.join(file)).expect("the sound's file");
        if encoding == SoundEncoding::Qoa {
            let music = qoa::decode(&bytes, Limits::default()).expect("music the game reads");
            assert_eq!(
                music.header,
                qoa::Header {
                    channels: 1,
                    sample_rate: 48_000,
                    samples: length as u32
                }
            );
        } else {
            let sound = kpcm::decode(&bytes, Limits::default()).expect("a sound the game reads");
            assert_eq!(
                sound.header,
                kpcm::Header {
                    channels: 1,
                    sample_rate: 48_000,
                    frames: length as u32
                }
            );
            let samples: Vec<i16> = source.samples.iter().map(|&x| pcm::to_i16(x)).collect();
            assert!(sound.samples == samples, "{job}: its samples, as the WAV's");
        }
    }

    // The group holds packed pages and a tile set's, whose files sort apart:
    // a second cook still finds it up to date, and changes nothing.
    let first = files(&out);
    let again = cook(assets(), &out).expect("a cook");
    assert!(
        again.jobs.iter().all(|job| job.state == JobState::Fresh),
        "a job was cooked again"
    );
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    assert_eq!(files(&out), first);
}

#[test]
fn the_sandbox_s_pack_reads_as_its_loose_files_do() {
    let out = dir("workspace_pack");
    cook(assets(), &out).expect("a cook");
    // The sprites' atlas file and its two pages, the menus' atlas file, its
    // page and their font's file, the nine sounds, the button prompts'
    // table, the six prefabs, the menus' look and the field.
    assert_eq!(round_trip(&out), 24);
}

#[test]
fn the_sandbox_s_check_names_every_file_a_job_reads_or_skips() {
    let out = dir("workspace_check");
    let checked =
        nadir_cook::check(assets(), &out.join("cooked"), &Default::default()).expect("a check");
    // Every file below `assets/` but the hidden ones is read by a job, or
    // listed as not cooked.
    let mut named: Vec<String> = checked
        .jobs
        .iter()
        .flat_map(|job| job.inputs.iter().map(|input| input.path.clone()))
        .chain(checked.skipped.iter().map(|(path, _)| path.clone()))
        .collect();
    named.sort();
    named.dedup();
    let all: Vec<String> = files(assets())
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !name.split('/').any(|part| part.starts_with('.')))
        .collect();
    assert_eq!(named, all);
    // Each job reads its own kind's files.
    for job in &checked.jobs {
        let kind = match job.name.split('/').next() {
            Some("atlas") => Kind::Atlas,
            Some("audio") => Kind::Sound,
            Some("data") => Kind::Data,
            Some("ldtk") => Kind::Levels,
            other => panic!("{other:?}"),
        };
        assert_eq!(job.kind, kind, "{}", job.name);
        assert_eq!(job.state, JobState::Stale, "{}", job.name);
        assert!(!job.inputs.is_empty(), "{}", job.name);
    }
    // The field reads its project, the tile sets it draws, and the
    // prefabs its entities spawn.
    let field = checked
        .jobs
        .iter()
        .find(|job| job.name == "ldtk/levels/field")
        .expect("the field's job");
    let roles: Vec<(&str, Role)> = field
        .inputs
        .iter()
        .map(|input| (input.path.as_str(), input.role))
        .collect();
    assert!(
        roles.contains(&("levels/field.ldtk", Role::Project)),
        "{roles:?}"
    );
    assert!(
        roles.contains(&("sprites/tiles.png", Role::Tileset)),
        "{roles:?}"
    );
    assert!(
        roles.contains(&("sprites/tiles.sprite.jsonc", Role::Sidecar)),
        "{roles:?}"
    );
    assert!(
        roles.contains(&("data/prefabs/tree.jsonc", Role::Prefab)),
        "{roles:?}"
    );
    assert!(!out.join("cooked").exists());
}

/// The fleet's tables and their schemas, by their paths below its assets.
fn fleet_tables() -> Vec<(String, String)> {
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../../games/fleet/assets/data");
    let files = files(Path::new(data)).into_iter();
    let tables =
        files.filter(|(name, _)| name.ends_with(".csv") || name.ends_with(".schema.jsonc"));
    tables
        .map(|(name, bytes)| {
            let text = String::from_utf8(bytes).expect("text");
            (format!("data/{name}"), text)
        })
        .collect()
}

#[test]
fn a_broken_reference_in_any_of_the_fleet_s_tables_fails_the_cook() {
    let root = dir("workspace_fleet");
    let (source, out) = (root.join("source"), root.join("out"));
    let tables = fleet_tables();
    for (path, text) in &tables {
        write(&source, path, text);
    }
    let report = cook(&source, &out).expect("the fleet's tables cook");
    let csv = tables.iter().filter(|(path, _)| path.ends_with(".csv"));
    assert_eq!(report.jobs.len(), csv.count());
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);

    // A cell of each column that refers to another table, given an id that
    // the table does not have; and an id that is referred to, given another
    // name.
    let broken = [
        (
            "hulls",
            ",raider_gun,",
            ",railgun,",
            "gun",
            "railgun",
            "guns",
        ),
        (
            "items",
            "item_autocannon,autocannon,",
            "item_autocannon,railgun,",
            "gun",
            "railgun",
            "guns",
        ),
        (
            "items",
            "item_lance,,lance",
            "item_lance,,maser",
            "beam",
            "maser",
            "beams",
        ),
        (
            "modifiers",
            "\ncutter,",
            "\nmaser,",
            "item",
            "maser",
            "items",
        ),
        (
            "modifiers",
            "repeater,turn_rate",
            "repeater,luck",
            "stat",
            "luck",
            "stats",
        ),
        ("skills", ",thrust,", ",luck,", "stat", "luck", "stats"),
        (
            "loadout",
            "Nose,,lance",
            "Nose,,maser",
            "item",
            "maser",
            "items",
        ),
    ];
    let references = tables
        .iter()
        .map(|(_, text)| text.matches(r#""type": "reference""#).count());
    assert_eq!(references.sum::<usize>(), broken.len(), "each has its case");
    for (table, cell, wrong, column, id, to) in broken {
        let path = format!("data/{table}.csv");
        let (_, text) = tables.iter().find(|(at, _)| *at == path).expect("a table");
        assert_eq!(text.matches(cell).count(), 1, "{path}: {cell}");
        let changed = text.replace(cell, wrong);
        let line = 1 + changed[..changed.find(id).expect("the wrong id")]
            .matches('\n')
            .count();
        write(&source, &path, &changed);
        assert_eq!(
            cook(&source, &out)
                .expect_err("a broken reference")
                .to_string(),
            format!(
                "`{path}`: line {line}, column `{column}`: `{id}` is not an id of `data/{to}.csv`"
            )
        );
        write(&source, &path, text);
    }
    let (_, guns) = tables
        .iter()
        .find(|(at, _)| at == "data/guns.csv")
        .expect("the guns");
    write(
        &source,
        "data/guns.csv",
        guns.replace("\nrepeater,", "\npulse,"),
    );
    let error = cook(&source, &out).expect_err("a gun that an item needs is gone");
    assert!(
        error
            .to_string()
            .ends_with("column `gun`: `repeater` is not an id of `data/guns.csv`"),
        "{error}"
    );
    write(&source, "data/guns.csv", guns);
    assert!(cook(&source, &out).is_ok(), "and they cook again");
}
