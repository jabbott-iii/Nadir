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

//! Aseprite exports: their frames join their folder's atlas group, placed
//! in their canvas, and their tags become the sprite's clips.

use std::path::Path;

use nadir_codec::json::Value;
use nadir_codec::{Limits, atlas};
use nadir_cook::CookError;

use crate::common::{
    clips, cook, dir, files, frame_pixels, frames, int, jobs, kbj, plain, png, write,
};

/// A sheet of 3 frames of 8 × 8 across, each a block of one color, the
/// third with a clear border a pixel wide that the cook trims.
fn sheet() -> Vec<u8> {
    let mut pixels = vec![0u8; 24 * 8 * 4];
    for (frame, color) in [[200, 10, 10, 255], [10, 200, 10, 255], [10, 10, 200, 255]]
        .into_iter()
        .enumerate()
    {
        let inset = if frame == 2 { 1 } else { 0 };
        for y in inset..8 - inset {
            for x in inset..8 - inset {
                let at = (y * 24 + frame * 8 + x) * 4;
                pixels[at..at + 4].copy_from_slice(&color);
            }
        }
    }
    pixels
}

/// The export of [`sheet`]: frames Aseprite trimmed from a canvas of
/// 12 × 12, placed at (2, 3), (0, 0) and (4, 4), lasting 40, 60 and 80 ms,
/// with `tags`.
fn export(image: &str, tags: &str) -> String {
    let frame = |i: u32, x: u32, y: u32, ms: u32| {
        format!(
            r#"{{ "filename": "slime {i}.aseprite", "frame": {{ "x": {}, "y": 0, "w": 8, "h": 8 }},
               "rotated": false, "trimmed": true, "spriteSourceSize": {{ "x": {x}, "y": {y}, "w": 8, "h": 8 }},
               "sourceSize": {{ "w": 12, "h": 12 }}, "duration": {ms} }}"#,
            i * 8
        )
    };
    format!(
        r#"{{ "frames": [ {}, {}, {} ],
             "meta": {{ "app": "https://www.aseprite.org/", "version": "1.3", "image": "{image}",
                        "format": "RGBA8888", "size": {{ "w": 24, "h": 8 }}, "scale": "1",
                        "frameTags": {tags} }} }}"#,
        frame(0, 2, 3, 40),
        frame(1, 0, 0, 60),
        frame(2, 4, 4, 80)
    )
}

const TAGS: &str = r#"[ { "name": "squish", "from": 0, "to": 2, "direction": "pingpong" },
                        { "name": "pop", "from": 1, "to": 1, "direction": "forward", "repeat": "2" },
                        { "name": "idle", "from": 0, "to": 0, "direction": "reverse" } ]"#;

/// An export, `anim/slime.json`, its sheet, and an image beside them.
pub(crate) fn slime(source: &Path) {
    write(source, "anim/slime.png", png(24, 8, &sheet(), &[]));
    write(source, "anim/slime.json", export("Slime.png", TAGS));
    write(source, "anim/rock.png", plain(4, 4, [90, 90, 100, 255]));
}

/// The sprite `name` of the atlas file of `group`, as the game reads it.
fn read_sprite(out: &Path, group: &str, name: &str) -> atlas::SpriteEntry {
    let bytes = std::fs::read(out.join(format!("atlas/{group}.kbj"))).expect("the atlas file");
    let file = atlas::parse(&bytes, Limits::default()).expect("an atlas the game reads");
    file.sprites
        .into_iter()
        .find(|sprite| sprite.name == name)
        .expect("the sprite")
}

#[test]
fn an_export_s_frames_are_placed_in_its_canvas_and_its_tags_are_clips() {
    let root = dir("export");
    let (source, out) = (root.join("source"), root.join("out"));
    slime(&source);
    let report = cook(&source, &out).expect("a cook");
    // The sheet is the export's, not a sprite of its own; its name's case
    // in the export does not matter.
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let atlas_file = kbj(&out, "atlas/anim.kbj");
    let names: Vec<&str> = atlas_file
        .get("sprites")
        .and_then(Value::as_array)
        .expect("sprites")
        .iter()
        .map(|sprite| sprite.get("name").and_then(Value::as_str).expect("a name"))
        .collect();
    assert_eq!(names, ["anim/rock", "anim/slime"]);

    let slime = crate::common::sprite(&atlas_file, "anim/slime");
    let placed: Vec<[u32; 6]> = frames(slime)
        .iter()
        .map(|frame| ["w", "h", "ox", "oy", "sw", "sh"].map(|key| int(frame, key)))
        .collect();
    // Aseprite's place in the canvas, and the cook's own trim of the third.
    assert_eq!(
        placed,
        [
            [8, 8, 2, 3, 12, 12],
            [8, 8, 0, 0, 12, 12],
            [6, 6, 5, 5, 12, 12]
        ]
    );
    let blue = frame_pixels(&out, &atlas_file, &frames(slime)[2]);
    assert_eq!(blue, (6, 6, [10, 10, 200, 255].repeat(36)));

    let sprite = read_sprite(&out, "anim", "anim/slime");
    assert_eq!(
        sprite.kind,
        atlas::SpriteKind::Pivot([6.0, 12.0]),
        "the default pivot: the canvas's bottom center"
    );
    let clips = clips(&sprite);
    assert_eq!(
        clips,
        [
            ("idle", true, vec![(0, 40)]),
            ("pop", false, vec![(1, 60), (1, 60)]),
            ("squish", true, vec![(0, 40), (1, 60), (2, 80), (1, 60)]),
        ]
    );
    assert!(read_sprite(&out, "anim", "anim/rock").clips.is_empty());
}

#[test]
fn an_export_s_sidecar_gives_its_pivot_and_whether_it_is_trimmed() {
    let root = dir("export_sidecar");
    let (source, out) = (root.join("source"), root.join("out"));
    slime(&source);
    write(
        &source,
        "anim/slime.sprite.jsonc",
        r#"{ "trim": false, "pivot": [6, 11] }"#,
    );
    cook(&source, &out).expect("a cook");
    let sprite = read_sprite(&out, "anim", "anim/slime");
    assert_eq!(sprite.kind, atlas::SpriteKind::Pivot([6.0, 11.0]));
    // Untrimmed by the cook: Aseprite's own trim stays.
    let third = sprite.frames[2];
    assert_eq!(
        (third.width, third.height, third.offset_x, third.offset_y),
        (8, 8, 4, 4)
    );
    // A sheet's frames come from the export, not the sidecar.
    write(
        &source,
        "anim/slime.sprite.jsonc",
        r#"{ "frames": [8, 8] }"#,
    );
    assert!(matches!(
        cook(&source, &out),
        Err(CookError::Config { path, .. }) if path == "anim/slime.sprite.jsonc"
    ));
}

#[test]
fn an_export_s_mistakes_are_named() {
    // A test's name, the files it writes over the export's (each a path
    // and the name of what to write there), and the error it expects.
    type Case = (
        &'static str,
        &'static [(&'static str, &'static [u8])],
        fn(&CookError) -> bool,
    );
    let cases: [Case; 6] = [
        // No sheet beside it.
        ("missing", &[], |error| {
            matches!(error, CookError::Config { path, reason }
                if path == "anim/slime.json" && reason.contains("`Slime.png` is not a PNG"))
        }),
        // A sheet of another size than it says.
        ("size", &[("anim/slime.png", &[])], |error| {
            matches!(error, CookError::Layout { path, reason }
                if path == "anim/slime.json" && reason.contains("4 × 4"))
        }),
        // A sheet with a sidecar of its own.
        (
            "sheet_sidecar",
            &[
                ("anim/sheet.png", b"sheet"),
                ("anim/slime.json", b"other"),
                ("anim/Sheet.sprite.jsonc", b"{}"),
            ],
            |error| matches!(error, CookError::Config { path, .. } if path == "anim/Sheet.sprite.jsonc"),
        ),
        // Two exports of one sheet.
        (
            "twice",
            &[("anim/slime.png", b"sheet"), ("anim/copy.json", b"copy")],
            |error| {
                matches!(error, CookError::Claimed { path, first, second }
                    if path == "anim/slime.png" && first == "anim/copy.json" && second == "anim/slime.json")
            },
        ),
        // The json-hash form.
        (
            "hash",
            &[("anim/slime.png", b"sheet"), ("anim/slime.json", b"hash")],
            |error| {
                matches!(error, CookError::Decode { path, error: nadir_codec::CodecError::Aseprite { at, .. } }
                if path == "anim/slime.json" && at == "frames")
            },
        ),
        // An image of the sprite's name beside an export of another sheet.
        (
            "name",
            &[
                ("anim/sheet.png", b"sheet"),
                ("anim/slime.json", b"other"),
                ("anim/slime.png", b"plain"),
            ],
            |error| {
                matches!(error, CookError::SpriteNameTaken { name, first, second }
                    if name == "anim/slime" && first == "anim/slime.png" && second == "anim/slime.json")
            },
        ),
    ];
    for (test, files, expected) in cases {
        let root = dir(&format!("export_{test}"));
        let source = root.join("source");
        write(&source, "anim/slime.json", export("Slime.png", TAGS));
        for &(path, what) in files {
            let bytes = match what {
                b"sheet" => png(24, 8, &sheet(), &[]),
                b"plain" => plain(2, 2, [1, 2, 3, 255]),
                b"copy" => export("slime.png", "[]").into_bytes(),
                b"hash" => br#"{ "frames": { "slime 0.aseprite": { "frame": { "x": 0, "y": 0, "w": 8, "h": 8 } } },
                                 "meta": { "image": "slime.png", "size": { "w": 24, "h": 8 } } }"#
                    .to_vec(),
                b"other" => export("sheet.png", "[]").into_bytes(),
                b"{}" => b"{}".to_vec(),
                _ => plain(4, 4, [0, 0, 0, 0]),
            };
            write(&source, path, bytes);
        }
        let error = cook(&source, &root.join("out")).expect_err(test);
        assert!(expected(&error), "{test}: {error:?}");
    }
}

#[test]
fn changing_an_export_cooks_only_its_group_again_to_what_a_clean_cook_writes() {
    let root = dir("export_changed");
    let (source, out) = (root.join("source"), root.join("out"));
    slime(&source);
    write(&source, "other/tree.png", plain(4, 8, [10, 90, 10, 255]));
    cook(&source, &out).expect("a cook");
    // A frame's time, and only that.
    let longer = export("Slime.png", TAGS).replacen(r#""duration": 60"#, r#""duration": 70"#, 1);
    write(&source, "anim/slime.json", longer);
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [
            ("atlas/anim".to_string(), true),
            ("atlas/other".to_string(), false)
        ]
    );
    let pop = &read_sprite(&out, "anim", "anim/slime").clips[1];
    assert_eq!(pop.frames[0].millis, 70);
    let clean = root.join("clean");
    cook(&source, &clean).expect("a cook");
    assert_eq!(files(&out), files(&clean));
    // The sheet is the group's file too.
    let mut pixels = sheet();
    pixels[3] = 128;
    write(&source, "anim/slime.png", png(24, 8, &pixels, &[]));
    assert_eq!(
        jobs(&cook(&source, &out).expect("a cook")),
        [
            ("atlas/anim".to_string(), true),
            ("atlas/other".to_string(), false)
        ]
    );
}

/// The export of [`sheet`] with `slices`, and no tags.
fn sliced(slices: &str) -> String {
    let text = export("slime.png", "[]");
    let with = text.replace(
        r#""frameTags": []"#,
        &format!(r#""frameTags": [], "slices": {slices}"#),
    );
    assert_ne!(with, text);
    with
}

/// The names of a sprite's points, each with its frames, its place and its
/// angle.
fn points(sprite: &atlas::SpriteEntry) -> Vec<(&str, [u32; 2], [f32; 2], f32)> {
    sprite
        .points
        .iter()
        .map(|point| {
            (
                point.name.as_str(),
                [point.from, point.to],
                point.at,
                point.angle,
            )
        })
        .collect()
}

/// The names of a sprite's shapes, each with its frames and its parts.
fn shapes(sprite: &atlas::SpriteEntry) -> Vec<(&str, [u32; 2], &[atlas::PartEntry])> {
    sprite
        .shapes
        .iter()
        .map(|shape| {
            (
                shape.name.as_str(),
                [shape.from, shape.to],
                shape.parts.as_slice(),
            )
        })
        .collect()
}

#[test]
fn an_export_s_slices_are_boxes_and_points_that_its_sidecar_may_replace() {
    let root = dir("export_slices");
    let (source, out) = (root.join("source"), root.join("out"));
    slime(&source);
    // In the canvas of 12 × 12, not in the trimmed frames. The hand moves on
    // the third frame.
    let slices = r#"[ { "name": "hand", "keys": [
            { "frame": 0, "bounds": { "x": 8, "y": 4, "w": 2, "h": 4 }, "pivot": { "x": 2, "y": 1 } },
            { "frame": 2, "bounds": { "x": 9, "y": 2, "w": 2, "h": 4 }, "pivot": { "x": 2, "y": 1 } } ] },
        { "name": "body", "keys": [ { "frame": 0, "bounds": { "x": 1, "y": 2, "w": 10, "h": 9 } } ] } ]"#;
    write(&source, "anim/slime.json", sliced(slices));
    cook(&source, &out).expect("a cook");
    let boxed = |at: [f32; 2], half: [f32; 2]| atlas::PartEntry::Box { at, half };
    // From the default pivot, the canvas's bottom center: (6, 12).
    let sprite = read_sprite(&out, "anim", "anim/slime");
    assert_eq!(
        points(&sprite),
        [
            ("body", [0, 2], [0.0, -5.5], 0.0),
            ("hand", [0, 1], [4.0, -7.0], 0.0),
            ("hand", [2, 2], [5.0, -9.0], 0.0),
        ]
    );
    assert_eq!(
        shapes(&sprite),
        [
            ("body", [0, 2], &[boxed([0.0, -5.5], [5.0, 4.5])][..]),
            ("hand", [0, 1], &[boxed([3.0, -6.0], [1.0, 2.0])]),
            ("hand", [2, 2], &[boxed([4.0, -8.0], [1.0, 2.0])]),
        ]
    );
    // An image beside it has none.
    let rock = read_sprite(&out, "anim", "anim/rock");
    assert_eq!((rock.points, rock.shapes), (Vec::new(), Vec::new()));

    // The sidecar's pivot moves them, and its entries take their place: a
    // point on every frame, a shape on one.
    write(
        &source,
        "anim/slime.sprite.jsonc",
        r#"{ "pivot": [6, 6],
             "points": [ { "name": "hand", "at": [3, 1], "angle": 1.5 } ],
             "shapes": [ { "name": "body", "circle": { "at": [0, 1], "radius": 5 }, "frame": 1 } ] }"#,
    );
    cook(&source, &out).expect("a cook");
    let sprite = read_sprite(&out, "anim", "anim/slime");
    assert_eq!(
        points(&sprite),
        [
            ("body", [0, 2], [0.0, 0.5], 0.0),
            ("hand", [0, 2], [3.0, 1.0], 1.5),
        ]
    );
    let circle = atlas::PartEntry::Circle {
        at: [0.0, 1.0],
        radius: 5.0,
    };
    assert_eq!(
        shapes(&sprite),
        [
            ("body", [0, 0], &[boxed([0.0, 0.5], [5.0, 4.5])][..]),
            ("body", [1, 1], &[circle]),
            ("body", [2, 2], &[boxed([0.0, 0.5], [5.0, 4.5])]),
            ("hand", [0, 1], &[boxed([3.0, 0.0], [1.0, 2.0])]),
            ("hand", [2, 2], &[boxed([4.0, -2.0], [1.0, 2.0])]),
        ]
    );
}

#[test]
fn an_image_s_sidecar_gives_its_points_and_shapes() {
    let root = dir("sidecar_places");
    let (source, out) = (root.join("source"), root.join("out"));
    // Two frames of 8 × 8, the second of clear pixels: its points stay.
    let mut sheet = vec![0u8; 16 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let at = (y * 16 + x) * 4;
            sheet[at..at + 4].copy_from_slice(&[90, 90, 100, 255]);
        }
    }
    write(&source, "ships/scout.png", png(16, 8, &sheet, &[]));
    write(
        &source,
        "ships/scout.sprite.jsonc",
        r#"{ // Facing right.
             "frames": [8, 8], "pivot": [4, 4],
             "points": [ { "name": "muzzle", "at": [4, 0] },
                         { "name": "muzzle", "at": [3.5, 0.25], "angle": -0.5, "frame": 1 } ],
             "shapes": [ { "name": "hull", "parts": [ { "polygon": [[-4, -3], [4, 0], [-4, 3]] },
                                                      { "circle": { "at": [-2, 0], "radius": 2 } } ] } ] }"#,
    );
    cook(&source, &out).expect("a cook");
    let sprite = read_sprite(&out, "ships", "ships/scout");
    assert_eq!(
        points(&sprite),
        [
            ("muzzle", [0, 0], [4.0, 0.0], 0.0),
            ("muzzle", [1, 1], [3.5, 0.25], -0.5),
        ]
    );
    let hull = [
        atlas::PartEntry::Polygon(vec![[-4.0, -3.0], [4.0, 0.0], [-4.0, 3.0]]),
        atlas::PartEntry::Circle {
            at: [-2.0, 0.0],
            radius: 2.0,
        },
    ];
    assert_eq!(shapes(&sprite), [("hull", [0, 1], &hull[..])]);
    // The same files cook to the same bytes.
    let again = root.join("again");
    cook(&source, &again).expect("a cook");
    assert_eq!(files(&out), files(&again));

    // A mistake in the entry is the sidecar's; a frame the sheet does not
    // have, the image's.
    let refused = |sidecar: &str| {
        write(&source, "ships/scout.sprite.jsonc", sidecar);
        cook(&source, &out).expect_err("refused").to_string()
    };
    assert_eq!(
        refused(r#"{ "points": [ { "name": "muzzle", "at": [4] } ] }"#),
        "`ships/scout.sprite.jsonc`: `points[0].at` must be two numbers, `[x, y]`, in pixels from the pivot"
    );
    assert_eq!(
        refused(
            r#"{ "frames": [8, 8], "points": [ { "name": "muzzle", "at": [4, 0], "frame": 2 } ] }"#
        ),
        "`ships/scout.png`: its sidecar's `points[0].frame` names frame 2, and the sprite's last is 1, counted from 0"
    );
}

/// A polygon part.
fn polygon(points: &[[f32; 2]]) -> atlas::PartEntry {
    atlas::PartEntry::Polygon(points.to_vec())
}

#[test]
fn an_export_s_frames_are_traced_where_they_are_in_its_canvas() {
    let root = dir("export_trace");
    let (source, out) = (root.join("source"), root.join("out"));
    slime(&source);
    // The body is a slice too, whose place the trace takes on two frames.
    let slices = r#"[ { "name": "body", "keys": [ { "frame": 0, "bounds": { "x": 1, "y": 2, "w": 10, "h": 9 } } ] } ]"#;
    write(&source, "anim/slime.json", sliced(slices));
    write(
        &source,
        "anim/slime.sprite.jsonc",
        r#"{ "pivot": [6, 6],
             "shapes": [ { "name": "body", "trace": {}, "frame": [1, 2] },
                         { "name": "skin", "trace": {} } ] }"#,
    );
    cook(&source, &out).expect("a cook");
    // Blocks of 8 px at (2, 3) and (0, 0), and of 6 px at (5, 5): the third
    // has a clear border 1 px wide in its frame at (4, 4).
    let block = |left: f32, top: f32, size: f32| {
        let (right, bottom) = (left + size, top + size);
        [polygon(&[
            [left, top],
            [right, top],
            [right, bottom],
            [left, bottom],
        ])]
    };
    let sprite = read_sprite(&out, "anim", "anim/slime");
    assert_eq!(
        shapes(&sprite),
        [
            (
                "body",
                [0, 0],
                &[atlas::PartEntry::Box {
                    at: [0.0, 0.5],
                    half: [5.0, 4.5],
                }][..]
            ),
            ("body", [1, 1], &block(-6.0, -6.0, 8.0)),
            ("body", [2, 2], &block(-1.0, -1.0, 6.0)),
            ("skin", [0, 0], &block(-4.0, -3.0, 8.0)),
            ("skin", [1, 1], &block(-6.0, -6.0, 8.0)),
            ("skin", [2, 2], &block(-1.0, -1.0, 6.0)),
        ]
    );
}

/// A sheet of frames of 8 × 8 across, each from its rows of letters: `#`
/// opaque, `+` of alpha 128, `-` of alpha 127, any other clear.
fn drawn(frames: &[[&str; 8]]) -> Vec<u8> {
    let width = frames.len() * 8;
    let mut pixels = vec![0u8; width * 8 * 4];
    for (frame, rows) in frames.iter().enumerate() {
        for (y, row) in rows.iter().enumerate() {
            for (x, letter) in row.bytes().enumerate() {
                let alpha = match letter {
                    b'#' => 255,
                    b'+' => 128,
                    b'-' => 127,
                    _ => 0,
                };
                let at = (y * width + frame * 8 + x) * 4;
                pixels[at..at + 4].copy_from_slice(&[90, 90, 100, alpha]);
            }
        }
    }
    png(width as u32, 8, &pixels, &[])
}

#[test]
fn an_image_s_sidecar_asks_for_a_trace_of_each_frame() {
    let root = dir("image_trace");
    let (source, out) = (root.join("source"), root.join("out"));
    let clear = "........";
    let l = [
        clear, ".##.....", ".##.....", ".######.", ".######.", clear, clear, clear,
    ];
    let glow = [
        "--------", "--------", "--++++--", "--+##+--", "--+##+--", "--++++--", "--------",
        "--------",
    ];
    write(&source, "ships/scout.png", drawn(&[l, l, [clear; 8], glow]));
    write(
        &source,
        "ships/scout.sprite.jsonc",
        r#"{ "frames": [8, 8], "pivot": [4, 4],
             "shapes": [ { "name": "hull", "trace": {} },
                         { "name": "light", "trace": { "tolerance": 0, "alpha": 1 }, "frame": 3 },
                         { "name": "core", "trace": { "alpha": 255 }, "frame": 3 } ] }"#,
    );
    cook(&source, &out).expect("a cook");
    let sprite = read_sprite(&out, "ships", "ships/scout");
    let square = |half: f32| {
        [polygon(&[
            [-half, -half],
            [half, -half],
            [half, half],
            [-half, half],
        ])]
    };
    let hull = [
        polygon(&[[-3.0, -3.0], [-1.0, -3.0], [-1.0, -1.0], [-3.0, 1.0]]),
        polygon(&[[-1.0, -1.0], [3.0, -1.0], [3.0, 1.0], [-3.0, 1.0]]),
    ];
    // The clear frame has no hull, and pixels of alpha 127 are not solid.
    assert_eq!(
        shapes(&sprite),
        [
            ("core", [3, 3], &square(1.0)[..]),
            ("hull", [0, 1], &hull),
            ("hull", [3, 3], &square(2.0)),
            ("light", [3, 3], &square(4.0)),
        ]
    );
    // The same files cook to the same bytes.
    let again = root.join("again");
    cook(&source, &again).expect("a cook");
    assert_eq!(files(&out), files(&again));
}

#[test]
fn a_trace_that_cannot_be_made_names_the_image_and_the_entry() {
    let root = dir("trace_refused");
    let (source, out) = (root.join("source"), root.join("out"));
    // 40 islands of one pixel.
    let mut pixels = vec![0u8; 80 * 4];
    for x in 0..40 {
        pixels[x * 8 + 3] = 200;
    }
    write(&source, "fx/dust.png", png(80, 1, &pixels, &[]));
    let refused = |sidecar: &str| {
        write(&source, "fx/dust.sprite.jsonc", sidecar);
        cook(&source, &out).expect_err("refused").to_string()
    };
    assert_eq!(
        refused(r#"{ "shapes": [ { "name": "dust", "trace": {} } ] }"#),
        "`fx/dust.png`: its sidecar's `shapes[0].trace` comes to more than 32 convex parts on frame 0: raise its `tolerance`, or write the shape as `parts`"
    );
    assert_eq!(
        refused(r#"{ "shapes": [ { "name": "dust", "trace": { "alpha": 201 } } ] }"#),
        "`fx/dust.png`: its sidecar's `shapes[0].trace` finds no pixel of alpha 201 or more on any frame it holds on"
    );
    assert_eq!(
        refused(r#"{ "shapes": [ { "name": "dust", "trace": { "alpha": 0 } } ] }"#),
        "`fx/dust.sprite.jsonc`: `shapes[0].trace.alpha` must be a whole number of 1 to 255"
    );
}
