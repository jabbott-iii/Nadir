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

//! What the cook refuses, warns about and leaves alone.

use std::fs::{self, File};
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nadir_cook::{CACHE, CookError};

use crate::common::{case_sensitive, cook, dir, files, jobs, plain, png, write};
use crate::tree;

#[test]
fn names_that_differ_only_in_case_are_refused() {
    let root = dir("case");
    let source = root.join("source");
    std::fs::create_dir_all(&source).expect("make the folder");
    // Only where the file system can hold both names: the rules are tested
    // on lists of names in `scan.rs` on every system.
    if !case_sensitive(&source) {
        return;
    }
    write(&source, "chars/Hero.png", plain(2, 2, [1, 2, 3, 255]));
    write(&source, "chars/hero.png", plain(2, 2, [1, 2, 3, 255]));
    assert_eq!(
        cook(&source, &root.join("out")).map(drop),
        Err(CookError::CaseCollision {
            first: "chars/Hero.png".to_string(),
            second: "chars/hero.png".to_string(),
        })
    );
}

#[test]
fn two_groups_that_one_file_name_would_hold_are_refused() {
    let root = dir("groups");
    let source = root.join("source");
    write(&source, "Été/a.png", plain(2, 2, [1, 2, 3, 255]));
    write(&source, "other/b.png", plain(2, 2, [1, 2, 3, 255]));
    write(&source, "other/atlas.jsonc", r#"{ "group": "été" }"#);
    assert_eq!(
        cook(&source, &root.join("out")).map(drop),
        Err(CookError::OutputCollision {
            first: "atlas/Été.kbj".to_string(),
            second: "atlas/été.kbj".to_string(),
        })
    );
}

#[test]
fn two_groups_whose_folders_one_name_would_hold_are_refused() {
    let root = dir("group_folders");
    let source = root.join("source");
    write(&source, "Été/t/a.png", plain(2, 2, [1, 2, 3, 255]));
    write(&source, "other/b.png", plain(2, 2, [1, 2, 3, 255]));
    write(&source, "other/atlas.jsonc", r#"{ "group": "été/x" }"#);
    assert_eq!(
        cook(&source, &root.join("out")).map(drop),
        Err(CookError::OutputCollision {
            first: "atlas/Été".to_string(),
            second: "atlas/été".to_string(),
        })
    );
}

#[test]
fn a_wrong_file_is_named_in_its_error() {
    let root = dir("wrong");
    let (source, out) = (root.join("source"), root.join("out"));
    tree(&source);
    write(&source, "chars/hero.sprite.jsonc", r#"{ "frame": [8, 8] }"#);
    assert!(matches!(
        cook(&source, &out),
        Err(CookError::Config { path, .. }) if path == "chars/hero.sprite.jsonc"
    ));
    write(
        &source,
        "chars/hero.sprite.jsonc",
        r#"{ "frames": [7, 8] }"#,
    );
    assert_eq!(
        cook(&source, &out).map(drop),
        Err(CookError::Layout {
            path: "chars/hero.png".to_string(),
            reason: "a 16 × 8 image is not a whole number of frames of 7 × 8".to_string(),
        })
    );
    write(
        &source,
        "chars/hero.sprite.jsonc",
        r#"{ "frames": [8, 8] }"#,
    );
    write(
        &source,
        "tiles/ground.sprite.jsonc",
        r#"{ "tiles": [16, 5] }"#,
    );
    assert_eq!(
        cook(&source, &out).map(drop),
        Err(CookError::Layout {
            path: "tiles/ground.png".to_string(),
            reason: "a 32 × 16 image is not a whole number of tiles of 16 × 5".to_string(),
        })
    );
    write(
        &source,
        "tiles/ground.sprite.jsonc",
        r#"{ "tiles": [16, 16] }"#,
    );
    write(&source, "props/atlas.jsonc", r#"{ "group": "World" }"#);
    assert!(matches!(
        cook(&source, &out),
        Err(CookError::Config { path, .. }) if path == "props/atlas.jsonc"
    ));
    write(&source, "props/atlas.jsonc", "{}");
    write(&source, "props/rock.png", b"not a PNG");
    assert!(matches!(
        cook(&source, &out),
        Err(CookError::Decode { path, .. }) if path == "props/rock.png"
    ));
}

#[test]
fn an_atlas_the_game_could_not_read_is_refused() {
    let root = dir("unreadable");
    let source = root.join("source");
    write(&source, "g/a.png", plain(2, 2, [1, 2, 3, 255]));
    // A pivot past what an `f32` holds, which the game's numbers are.
    write(&source, "g/a.sprite.jsonc", r#"{ "pivot": [1, 1e39] }"#);
    assert!(matches!(
        cook(&source, &root.join("out")),
        Err(CookError::Encode { path, error: nadir_codec::CodecError::Atlas { .. } })
            if path == "atlas/g.kbj"
    ));
}

#[test]
fn the_output_folder_and_the_source_folder_must_not_hold_each_other() {
    let root = dir("overlap");
    let source = root.join("source");
    tree(&source);
    assert!(matches!(
        cook(&source, &source.join("cooked/deeper")),
        Err(CookError::Overlap { .. })
    ));
    assert!(
        !source.join("cooked").exists(),
        "a refused cook makes no folder"
    );
    assert!(matches!(
        cook(&source, &source),
        Err(CookError::Overlap { .. })
    ));
    assert!(matches!(
        cook(&source, &root),
        Err(CookError::Overlap { .. })
    ));
}

#[test]
fn a_png_warns_for_color_chunks_but_not_for_srgb_or_text() {
    let root = dir("chunks");
    let source = root.join("source");
    let pixels = [9, 9, 9, 255];
    let gamma: [u8; 4] = 45_455u32.to_be_bytes();
    write(
        &source,
        "g/gamma.png",
        png(1, 1, &pixels, &[(b"gAMA", &gamma), (b"iCCP", b"p\0\0x")]),
    );
    write(
        &source,
        "g/srgb.png",
        png(1, 1, &pixels, &[(b"sRGB", &[0])]),
    );
    write(
        &source,
        "g/text.png",
        png(1, 1, &pixels, &[(b"tEXt", b"Software\0paint")]),
    );
    let report = cook(&source, &root.join("out")).expect("a cook");
    assert_eq!(
        report.warnings,
        ["`g/gamma.png` has gAMA, iCCP chunks, which the cook ignores: it takes every PNG as sRGB"]
    );
}

#[test]
fn files_no_pipeline_cooks_are_listed_and_nothing_fails_for_them() {
    let root = dir("skipped");
    let source = root.join("source");
    tree(&source);
    write(&source, "sfx/jump.wav", "RIFF");
    write(&source, ".git/config", "hidden");
    write(&source, "empty/atlas.jsonc", "{}");
    let report = cook(&source, &root.join("out")).expect("a cook");
    let skipped: Vec<&str> = report
        .skipped
        .iter()
        .map(|(path, _)| path.as_str())
        .collect();
    assert_eq!(skipped, ["readme.md", "sfx/jump.wav"]);
    assert_eq!(
        report.warnings,
        ["`empty/atlas.jsonc` is in a folder with no image, export or font, so it does nothing"]
    );
}

/// Makes a FIFO (a named pipe) at `path` with `mkfifo`, and says whether
/// one is there now: something that is not a regular file, a folder or a
/// link. Linux and macOS have the command. Windows has no FIFOs in its file
/// system, so there is nothing to check there: Git for Windows' `mkfifo`,
/// which may be on the `PATH`, succeeds but writes a shortcut file,
/// `<path>.lnk`, and leaves nothing at `path`.
fn fifo(path: &Path) -> bool {
    Command::new("mkfifo")
        .arg(path)
        .status()
        .is_ok_and(|status| status.success())
        && fs::symlink_metadata(path).is_ok_and(|metadata| {
            let kind = metadata.file_type();
            !kind.is_file() && !kind.is_dir() && !kind.is_symlink()
        })
}

/// What `run` gives, run on a thread of its own, or a failed test if it
/// takes more than 10 s: opening the FIFO `pipe` for reading waits until a
/// program opens it for writing.
fn without_waiting<T: Send + 'static>(pipe: &Path, run: impl FnOnce() -> T + Send + 'static) -> T {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        // Fails only once the test gave up waiting.
        let _ = send.send(run());
    });
    match receive.recv_timeout(Duration::from_secs(10)) {
        Ok(result) => result,
        Err(_) => {
            // A writer lets the waiting read go, so that the thread ends
            // with the test.
            drop(fs::OpenOptions::new().write(true).open(pipe));
            panic!("the cook waited for a writer of `{}`", pipe.display());
        }
    }
}

#[test]
fn a_source_that_is_not_a_regular_file_is_refused_without_waiting() {
    let root = dir("fifo_source");
    let (source, out) = (root.join("source"), root.join("out"));
    tree(&source);
    let pipe = source.join("chars/hero.png");
    fs::remove_file(&pipe).expect("remove the sheet");
    if fifo(&pipe) {
        let result = without_waiting(&pipe, move || cook(&source, &out).map(drop));
        assert_eq!(
            result,
            Err(CookError::Config {
                path: "chars/hero.png".to_string(),
                reason: "it is not a regular file, but a FIFO, a socket or a device, which the \
                         cook does not read"
                    .to_string(),
            })
        );
    }
    fs::remove_dir_all(root).expect("remove the test's folder");
}

#[test]
fn a_source_larger_than_the_cook_reads_is_refused_before_it_is_read() {
    let root = dir("large_source");
    let (source, out) = (root.join("source"), root.join("out"));
    tree(&source);
    // A sparse file: its length is set, and none of it is written, so it
    // takes no room on the disk. Read, it would be 512 MiB of zeros, which
    // are not a PNG.
    File::create(source.join("chars/hero.png"))
        .and_then(|file| file.set_len((512 << 20) + 1))
        .expect("make a file one byte larger than the most");
    assert_eq!(
        cook(&source, &out).map(drop),
        Err(CookError::Config {
            path: "chars/hero.png".to_string(),
            reason: "it is larger than the 512 MiB the cook reads of a file".to_string(),
        })
    );
    fs::remove_dir_all(root).expect("remove the test's folder");
}

#[test]
fn fifos_in_place_of_the_cache_or_an_output_are_replaced_without_waiting() {
    let root = dir("fifo_out");
    let (source, out) = (root.join("source"), root.join("out"));
    tree(&source);
    cook(&source, &out).expect("a cook");
    let cooked = files(&out);
    // The cache, which every job is then cooked again without; and an
    // output, whose job is then cooked again.
    for (path, again) in [
        (CACHE, [true, true, true]),
        ("atlas/chars.kbj", [true, false, false]),
    ] {
        let pipe = out.join(path);
        fs::remove_file(&pipe).expect("remove the file");
        if !fifo(&pipe) {
            break;
        }
        let (source, out) = (source.clone(), out.clone());
        let report = without_waiting(&pipe, move || cook(&source, &out)).expect("a cook");
        let groups = ["atlas/chars", "atlas/tiles", "atlas/world"];
        assert_eq!(
            jobs(&report),
            groups
                .iter()
                .zip(again)
                .map(|(job, again)| (job.to_string(), again))
                .collect::<Vec<_>>(),
            "{path}"
        );
        assert_eq!(files(&root.join("out")), cooked, "{path}");
    }
    fs::remove_dir_all(root).expect("remove the test's folder");
}
