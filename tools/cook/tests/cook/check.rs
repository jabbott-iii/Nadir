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

//! `check`: which jobs a cook would cook, found without writing anything;
//! and what each job reads, with its role, as a cook and a check report it.

use std::path::Path;

use nadir_codec::cook_report::{Input, Kind, Role};
use nadir_cook::{CookError, JobState, Options, Report};

use crate::common::{age, cook, cook_with, dir, jobs, plain, tone16, wav16, write, written};

/// Checks `source` into `out` as the cooker `test`, as [`cook`] cooks.
fn check(source: &Path, out: &Path, force: bool) -> Result<Report, CookError> {
    nadir_cook::check(
        source,
        out,
        &Options {
            force,
            cooker: "test".to_string(),
        },
    )
}

/// Each job's name and state.
fn states(report: &Report) -> Vec<(String, JobState)> {
    report
        .jobs
        .iter()
        .map(|job| (job.name.clone(), job.state))
        .collect()
}

/// The jobs of [`crate::tree`] and a data file, each in `state`.
fn all(state: JobState) -> Vec<(String, JobState)> {
    ["atlas/chars", "atlas/tiles", "atlas/world", "data/items"]
        .into_iter()
        .map(|name| (name.to_string(), state))
        .collect()
}

/// [`crate::tree`] and a data file, in `root/assets`, with `root/cooked`
/// for the output.
fn sources(root: &Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let (source, out) = (root.join("assets"), root.join("cooked"));
    crate::tree(&source);
    write(&source, "data/items.jsonc", "[1, 2, 3]");
    (source, out)
}

#[test]
fn a_check_before_any_cook_finds_every_job_stale_and_makes_no_folder() {
    let root = dir("check-first");
    let (source, out) = sources(&root);
    let checked = check(&source, &out, false).expect("a check");
    assert!(!out.exists(), "the check made the output folder");
    assert_eq!(states(&checked), all(JobState::Stale));
    for job in &checked.jobs {
        assert_eq!((job.files, job.counts), (0, None), "{}", job.name);
    }

    // The jobs it finds stale are those a cook then cooks, with the same
    // kinds and files, and the same files not cooked.
    let cooked = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&cooked),
        all(JobState::Cooked)
            .into_iter()
            .map(|(name, _)| (name, true))
            .collect::<Vec<_>>()
    );
    for (checked, cooked) in checked.jobs.iter().zip(&cooked.jobs) {
        assert_eq!(
            (checked.kind, &checked.inputs),
            (cooked.kind, &cooked.inputs),
            "{}",
            checked.name
        );
    }
    assert_eq!(
        checked.skipped,
        [(
            "readme.md".to_string(),
            "no pipeline cooks it yet".to_string()
        )]
    );
    assert_eq!(checked.skipped, cooked.skipped);
    assert_eq!(checked.warnings, cooked.warnings);
}

#[test]
fn a_check_after_a_cook_says_what_the_next_cook_would_do_and_writes_nothing() {
    let root = dir("check-after");
    let (source, out) = sources(&root);
    cook(&source, &out).expect("a cook");
    let long_ago = age(&out);

    // Up to date: the report of a cook that cooks nothing, whole.
    let checked = check(&source, &out, false).expect("a check");
    assert_eq!(written(&out, long_ago), Vec::<String>::new());
    assert_eq!(states(&checked), all(JobState::Fresh));
    let again = cook(&source, &out).expect("a cook");
    assert_eq!(checked, again);

    // One image changed: its group alone is stale, and the next cook
    // cooks it alone.
    write(&source, "chars/ghost.png", plain(8, 8, [1, 2, 3, 255]));
    let checked = check(&source, &out, false).expect("a check");
    assert_eq!(written(&out, long_ago), Vec::<String>::new());
    let mut expected = all(JobState::Fresh);
    expected[0].1 = JobState::Stale;
    assert_eq!(states(&checked), expected);
    let cooked = cook(&source, &out).expect("a cook");
    let stale: Vec<(String, bool)> = expected
        .into_iter()
        .map(|(name, state)| (name, state == JobState::Stale))
        .collect();
    assert_eq!(jobs(&cooked), stale);

    // Forced, every job is stale; another cooker's cache makes every job
    // stale too, as its cook would cook every one.
    let long_ago = age(&out);
    let forced = check(&source, &out, true).expect("a check");
    assert_eq!(states(&forced), all(JobState::Stale));
    let other = nadir_cook::check(
        &source,
        &out,
        &Options {
            force: false,
            cooker: "another".to_string(),
        },
    )
    .expect("a check");
    assert_eq!(states(&other), all(JobState::Stale));
    assert_eq!(written(&out, long_ago), Vec::<String>::new());
    assert_eq!(
        jobs(&cook_with(&source, &out, false, "test").expect("a cook")),
        all(JobState::Fresh)
            .into_iter()
            .map(|(name, _)| (name, false))
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_check_says_why_it_cannot_use_a_damaged_cache() {
    let root = dir("check-damaged");
    let (source, out) = sources(&root);
    cook(&source, &out).expect("a cook");
    std::fs::write(out.join(".cache.kbj"), b"KBJ1\x07").expect("spoil the cache");
    let checked = check(&source, &out, false).expect("a check");
    assert_eq!(states(&checked), all(JobState::Stale));
    let [warning] = checked.warnings.as_slice() else {
        panic!("{:?}", checked.warnings);
    };
    assert!(
        warning.starts_with("the cache `.cache.kbj` cannot be used, so every job is stale: "),
        "{warning}"
    );
    assert_eq!(
        std::fs::read(out.join(".cache.kbj")).expect("the cache"),
        b"KBJ1\x07"
    );
}

#[test]
fn a_check_refuses_what_a_cook_refuses_before_its_jobs() {
    let root = dir("check-refuses");
    let (source, out) = sources(&root);
    let error = check(&source, &source.join("cooked"), false).expect_err("they overlap");
    assert!(matches!(error, CookError::Overlap { .. }), "{error:?}");
    assert!(!source.join("cooked").exists());

    write(
        &source,
        "chars/nobody.sprite.jsonc",
        r#"{ "frames": [8, 8] }"#,
    );
    let refused = check(&source, &out, false).expect_err("an orphan sidecar");
    assert_eq!(
        refused,
        CookError::OrphanSidecar {
            path: "chars/nobody.sprite.jsonc".to_string(),
        }
    );
    assert!(!out.exists(), "the check made the output folder");
    assert_eq!(cook(&source, &out).expect_err("the same"), refused);
}

#[test]
fn a_file_only_its_cooking_refuses_leaves_its_job_stale() {
    let root = dir("check-not-json");
    let (source, out) = sources(&root);
    cook(&source, &out).expect("a cook");
    write(&source, "data/items.jsonc", "[1, 2,");
    let checked = check(&source, &out, false).expect("a check");
    let mut expected = all(JobState::Fresh);
    expected[3].1 = JobState::Stale;
    assert_eq!(states(&checked), expected);
    let error = cook(&source, &out).expect_err("not JSON");
    assert!(
        matches!(&error, CookError::Decode { path, .. } if path == "data/items.jsonc"),
        "{error:?}"
    );
}

/// What a job reads, by path as found and role.
fn inputs(list: &[(&str, Role)]) -> Vec<Input> {
    list.iter()
        .map(|&(path, role)| Input {
            path: path.to_string(),
            role,
        })
        .collect()
}

#[test]
fn each_job_names_its_kind_and_each_file_it_reads_with_its_role() {
    let root = dir("check-roles");
    let (source, out) = (root.join("assets"), root.join("cooked"));
    crate::aseprite::slime(&source);
    write(
        &source,
        "anim/slime.sprite.jsonc",
        r#"{ "pivot": [6, 12] }"#,
    );
    write(&source, "anim/atlas.jsonc", r#"{ "group": "creatures" }"#);
    crate::fonts::tiny(&source, crate::fonts::FONT);
    let quiet = wav16(1, 48_000, &tone16(4_800, 48_000, 440.0, 0.0));
    write(&source, "audio/sfx/Step.wav", &quiet);
    write(&source, "audio/sfx/Step.sound.jsonc", r#"{ "loop": true }"#);
    write(&source, "audio/music/theme.wav", &quiet);
    write(&source, "data/items.jsonc", "{}");
    crate::ldtk::sources_apart(&source, |_| {});

    let expected = [
        (
            "atlas/creatures",
            Kind::Atlas,
            inputs(&[
                ("anim/atlas.jsonc", Role::Group),
                ("anim/rock.png", Role::Image),
                ("anim/slime.json", Role::Export),
                ("anim/slime.png", Role::Sheet),
                ("anim/slime.sprite.jsonc", Role::Sidecar),
            ]),
        ),
        (
            "atlas/fonts",
            Kind::Atlas,
            inputs(&[
                ("fonts/tiny.fnt", Role::Font),
                ("fonts/tiny_0.png", Role::Page),
                // As found, not as the font names it, `Tiny_1.png`.
                ("fonts/tiny_1.png", Role::Page),
            ]),
        ),
        (
            "atlas/tiles",
            Kind::Atlas,
            inputs(&[
                ("tiles/ground.png", Role::Image),
                ("tiles/ground.sprite.jsonc", Role::Sidecar),
            ]),
        ),
        (
            "audio/music/theme",
            Kind::Sound,
            inputs(&[("audio/music/theme.wav", Role::Music)]),
        ),
        (
            "audio/sfx/step",
            Kind::Sound,
            inputs(&[
                ("audio/sfx/Step.sound.jsonc", Role::Sidecar),
                ("audio/sfx/Step.wav", Role::Sound),
            ]),
        ),
        (
            "data/items",
            Kind::Data,
            inputs(&[("data/items.jsonc", Role::Data)]),
        ),
        (
            "data/prefabs/big_rock",
            Kind::Data,
            inputs(&[("data/prefabs/big_rock.jsonc", Role::Prefab)]),
        ),
        (
            "data/prefabs/tree",
            Kind::Data,
            inputs(&[("data/prefabs/tree.jsonc", Role::Prefab)]),
        ),
        (
            "ldtk/levels/meadow",
            Kind::Levels,
            inputs(&[
                ("data/prefabs/big_rock.jsonc", Role::Prefab),
                ("data/prefabs/tree.jsonc", Role::Prefab),
                ("levels/meadow.ldtk", Role::Project),
                ("levels/meadow/0000-Meadow.ldtkl", Role::Level),
                ("tiles/ground.png", Role::Tileset),
                ("tiles/ground.sprite.jsonc", Role::Sidecar),
            ]),
        ),
    ];
    let named = |report: &Report| -> Vec<(String, Kind, Vec<Input>)> {
        report
            .jobs
            .iter()
            .map(|job| (job.name.clone(), job.kind, job.inputs.clone()))
            .collect()
    };
    let expected: Vec<(String, Kind, Vec<Input>)> = expected
        .into_iter()
        .map(|(name, kind, inputs)| (name.to_string(), kind, inputs))
        .collect();
    // Every role is met here.
    let mut roles: Vec<Role> = expected
        .iter()
        .flat_map(|(_, _, inputs)| inputs.iter().map(|input| input.role))
        .collect();
    roles.sort_by_key(|role| role.name());
    roles.dedup();
    assert_eq!(roles.len(), Role::ALL.len());

    assert_eq!(
        named(&check(&source, &out, false).expect("a check")),
        expected
    );
    assert_eq!(named(&cook(&source, &out).expect("a cook")), expected);
    assert_eq!(named(&cook(&source, &out).expect("a cook")), expected);
}
