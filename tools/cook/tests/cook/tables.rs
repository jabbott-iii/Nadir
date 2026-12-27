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

//! Tables: a CSV file below `data/`, or a JSONC one with a schema beside
//! it, is checked by its schema and cooks to KBJ, a list of records. What
//! each error says is tested with the code, in `src/table.rs`; here, that
//! a cook gives them, and what makes it check a table again.

use std::fs;
use std::path::Path;

use nadir_codec::cook_report::{Input, Kind, Role};
use nadir_codec::{Limits, json};
use nadir_cook::{CookError, Counts, JobState, Options};

use crate::common::{cook, dir, files, jobs, kbj, names, round_trip, write};

const HULLS: &str = "id,name,mass,guns\n\
                     raider,Raider,12.5,\"laser, flak\"\n\
                     hauler,\"Hauler, heavy\",90,\n";
const HULLS_SCHEMA: &str = r#"{
  "id": "id",
  "fields": {
    "id": { "type": "string" },
    "name": { "type": "string" },
    "mass": { "type": "number", "min": 1 },
    "guns": { "type": "list", "of": { "type": "reference", "table": "weapons/guns" }, "default": [] },
  },
}"#;
const GUNS: &str = "id,damage\nlaser,4\nflak,2\n";
const GUNS_SCHEMA: &str = r#"{
  "id": "id",
  "fields": { "id": { "type": "string" }, "damage": { "type": "integer", "min": 0 } },
}"#;

/// Two tables, `hulls`, which refers to `weapons/guns`, and a data file.
fn sources(source: &Path) {
    write(source, "data/hulls.csv", HULLS);
    write(source, "data/hulls.schema.jsonc", HULLS_SCHEMA);
    write(source, "data/weapons/Guns.csv", GUNS);
    write(source, "data/weapons/guns.schema.jsonc", GUNS_SCHEMA);
    write(source, "data/settings.jsonc", "{}");
}

/// Files' texts, by their paths.
type Files<'a> = &'a [(&'a str, &'a str)];

/// The file and the reason of the [`CookError::Config`] that cooking
/// `source` gives.
fn refused(source: &Path, out: &Path) -> (String, String) {
    match cook(source, out) {
        Err(CookError::Config { path, reason }) => (path, reason),
        other => panic!("the cook gave {other:?}"),
    }
}

/// Each job's name, and whether it was cooked, of a cook of `source`.
fn cooked(source: &Path, out: &Path) -> Vec<(String, bool)> {
    jobs(&cook(source, out).expect("a cook"))
}

/// The jobs of [`sources`], with whether each was cooked.
fn all([hulls, settings, guns]: [bool; 3]) -> Vec<(String, bool)> {
    vec![
        ("data/hulls".to_string(), hulls),
        ("data/settings".to_string(), settings),
        ("data/weapons/guns".to_string(), guns),
    ]
}

#[test]
fn tables_cook_to_lists_of_records_at_their_paths() {
    let root = dir("tables");
    let (source, out) = (root.join("source"), root.join("out"));
    sources(&source);
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(jobs(&report), all([true; 3]));
    assert_eq!(report.skipped, []);
    assert_eq!(report.warnings, Vec::<String>::new());
    let parse = |text| json::parse(text, Limits::default()).expect("JSON");
    assert_eq!(
        kbj(&out, "data/hulls.kbj"),
        parse(
            r#"[
  { "id": "raider", "name": "Raider", "mass": 12.5, "guns": ["laser", "flak"] },
  { "id": "hauler", "name": "Hauler, heavy", "mass": 90, "guns": [] }
]"#
        )
    );
    assert_eq!(
        kbj(&out, "data/weapons/guns.kbj"),
        parse(r#"[{ "id": "laser", "damage": 4 }, { "id": "flak", "damage": 2 }]"#)
    );
    // The schemas are the cook's alone.
    assert_eq!(
        names(&out),
        [
            ".cache.kbj",
            "data/hulls.kbj",
            "data/settings.kbj",
            "data/weapons/guns.kbj",
            "game.kpak",
        ]
    );
    assert_eq!(round_trip(&out), 3);

    let inputs = |list: &[(&str, Role)]| -> Vec<Input> {
        list.iter()
            .map(|&(path, role)| Input {
                path: path.to_string(),
                role,
            })
            .collect()
    };
    let [hulls, _, guns] = &report.jobs[..] else {
        panic!("three jobs");
    };
    for job in [hulls, guns] {
        assert_eq!(
            (job.kind, job.files, job.counts),
            (Kind::Data, 1, Some(Counts::Data))
        );
    }
    // The table a job is for is its data; the table it refers to is not.
    assert_eq!(
        hulls.inputs,
        inputs(&[
            ("data/hulls.csv", Role::Data),
            ("data/hulls.schema.jsonc", Role::Sidecar),
            ("data/weapons/Guns.csv", Role::Sidecar),
            ("data/weapons/guns.schema.jsonc", Role::Sidecar),
        ])
    );
    assert_eq!(
        guns.inputs,
        inputs(&[
            ("data/weapons/Guns.csv", Role::Data),
            ("data/weapons/guns.schema.jsonc", Role::Sidecar),
        ])
    );
}

#[test]
fn a_table_in_jsonc_cooks_to_the_bytes_the_same_one_in_csv_does() {
    let root = dir("tables_jsonc");
    let (source, out) = (root.join("source"), root.join("out"));
    sources(&source);
    cook(&source, &out).expect("a cook");
    let from_csv = files(&out.join("data"));
    fs::remove_file(source.join("data/hulls.csv")).expect("remove the CSV");
    write(
        &source,
        "data/hulls.jsonc",
        r#"[
  // The raiders' own.
  { "id": "raider", "guns": ["laser", "flak"], "name": "Raider", "mass": 12.5 },
  { "id": "hauler", "name": "Hauler, heavy", "mass": 90 },
]"#,
    );
    assert_eq!(cooked(&source, &out), all([true, false, false]));
    assert_eq!(files(&out.join("data")), from_csv);
}

#[test]
fn a_broken_reference_fails_the_cook() {
    let root = dir("tables_broken");
    let (source, out) = (root.join("source"), root.join("out"));
    sources(&source);
    write(
        &source,
        "data/hulls.csv",
        HULLS.replace("laser, flak", "laser, falk"),
    );
    assert_eq!(
        cook(&source, &out)
            .expect_err("a broken reference")
            .to_string(),
        "`data/hulls.csv`: line 2, column `guns`: `falk` is not an id of `data/weapons/Guns.csv`"
    );
    assert_eq!(names(&out), Vec::<String>::new(), "nothing written");
}

#[test]
fn tables_that_refer_to_each_other_and_to_themselves_cook() {
    let root = dir("tables_cycle");
    let (source, out) = (root.join("source"), root.join("out"));
    let schema = |field: &str, table: &str| {
        format!(
            r#"{{ "id": "id", "fields": {{ "id": {{ "type": "string" }},
                "{field}": {{ "type": "reference", "table": "{table}", "required": false }},
                "next": {{ "type": "reference", "table": "{field}s", "required": false }} }} }}"#
        )
    };
    write(&source, "data/bs.schema.jsonc", schema("a", "as"));
    write(&source, "data/bs.csv", "id,a\nb1,a2\n");
    write(&source, "data/as.schema.jsonc", schema("b", "bs"));
    write(&source, "data/as.csv", "id,b,next\na1,b1,b1\na2,,\n");
    let report = cook(&source, &out).expect("a cook");
    assert_eq!(
        jobs(&report),
        [("data/as".to_string(), true), ("data/bs".to_string(), true)]
    );
    assert_eq!(
        kbj(&out, "data/bs.kbj"),
        json::parse(r#"[{ "id": "b1", "a": "a2" }]"#, Limits::default()).expect("JSON")
    );
    // To itself: its own file is the job's data still.
    fs::remove_file(source.join("data/bs.csv")).expect("remove a table");
    fs::remove_file(source.join("data/bs.schema.jsonc")).expect("remove its schema");
    write(&source, "data/as.schema.jsonc", schema("a", "as"));
    write(&source, "data/as.csv", "id,a,next\na1,a2,\na2,a2,a1\n");
    let report = cook(&source, &out).expect("a cook");
    let roles: Vec<Role> = report.jobs[0].inputs.iter().map(|i| i.role).collect();
    assert_eq!(roles, [Role::Data, Role::Sidecar]);
    write(&source, "data/as.csv", "id,a\na1,a3\n");
    assert_eq!(
        refused(&source, &out),
        (
            "data/as.csv".to_string(),
            "line 2, column `a`: `a3` is not an id of `data/as.csv`".to_string()
        )
    );
}

#[test]
fn a_table_is_checked_again_when_one_it_refers_to_changes() {
    let root = dir("tables_changed");
    let (source, out) = (root.join("source"), root.join("out"));
    sources(&source);
    assert_eq!(cooked(&source, &out), all([true; 3]));
    assert_eq!(cooked(&source, &out), all([false; 3]));

    // The table it refers to, still with the ids it needs.
    write(&source, "data/weapons/Guns.csv", GUNS.replace("4", "5"));
    assert_eq!(cooked(&source, &out), all([true, false, true]));
    assert_eq!(cooked(&source, &out), all([false; 3]));

    // An id it needs, gone: the table that did not change is now wrong.
    write(&source, "data/weapons/Guns.csv", "id,damage\nlaser,5\n");
    let broken = (
        "data/hulls.csv".to_string(),
        "line 2, column `guns`: `flak` is not an id of `data/weapons/Guns.csv`".to_string(),
    );
    assert_eq!(refused(&source, &out), broken);
    // And again: a failed cook leaves the cache as it was.
    assert_eq!(refused(&source, &out), broken);
    write(&source, "data/weapons/Guns.csv", GUNS);
    assert_eq!(cooked(&source, &out), all([true, false, true]));

    // The schema of the table it refers to, which says what its ids are.
    write(
        &source,
        "data/weapons/guns.schema.jsonc",
        GUNS_SCHEMA.replace("\"min\": 0", "\"min\": 1"),
    );
    assert_eq!(cooked(&source, &out), all([true, false, true]));
    // Its own schema, and its own file, which the other does not read.
    write(
        &source,
        "data/hulls.schema.jsonc",
        HULLS_SCHEMA.replace("\"min\": 1", "\"min\": 2"),
    );
    assert_eq!(cooked(&source, &out), all([true, false, false]));
    write(&source, "data/hulls.csv", HULLS.replace("90", "91"));
    assert_eq!(cooked(&source, &out), all([true, false, false]));

    // What a clean cook of the same files makes.
    let clean = root.join("clean");
    cook(&source, &clean).expect("a cook");
    assert_eq!(files(&out), files(&clean));
}

#[test]
fn a_wrong_schema_is_refused_by_a_cook_and_a_check_before_the_jobs() {
    let root = dir("tables_schema");
    let string = r#"{ "id": "id", "fields": { "id": { "type": "string" } } }"#;
    // The files changed, by path, then the error's file and reason.
    let cases: [(Files<'_>, &str, &str); 7] = [
        (
            &[("data/hulls.schema.jsonc", "{}")],
            "data/hulls.schema.jsonc",
            "`fields` must name the table's fields, at least one",
        ),
        (
            &[(
                "data/weapons/guns.schema.jsonc",
                r#"{ "fields": { "id": { "type": "string" }, "damage": { "type": "integer" } } }"#,
            )],
            "data/hulls.schema.jsonc",
            "the field `guns`: its table `weapons/guns` has no `id` in its schema, so nothing can refer to its rows",
        ),
        (
            &[(
                "data/hulls.schema.jsonc",
                &HULLS_SCHEMA.replace("weapons/guns", "settings"),
            )],
            "data/hulls.schema.jsonc",
            "the field `guns`: its table `settings` is not there, or has no schema",
        ),
        (
            &[
                ("data/prefabs/gems.csv", "id\n"),
                ("data/prefabs/gems.schema.jsonc", string),
            ],
            "data/prefabs/gems.csv",
            "a table cannot be in `data/prefabs/`, whose files are prefabs",
        ),
        (
            &[
                ("data/particles/ships/fires.csv", "id\n"),
                ("data/particles/ships/fires.schema.jsonc", string),
            ],
            "data/particles/ships/fires.csv",
            "a table cannot be in `data/particles/`, whose files are particle emitters",
        ),
        (
            &[
                ("data/ui/styles.jsonc", "[]"),
                ("data/ui/styles.schema.jsonc", string),
            ],
            "data/ui/styles.jsonc",
            "a table cannot be in `data/ui/`, whose files are UI styles",
        ),
        (
            &[("data/costs.csv", "id\n")],
            "data/costs.csv",
            "there is no `costs.schema.jsonc` beside it, which says what its columns are",
        ),
    ];
    for (index, (changes, path, reason)) in cases.into_iter().enumerate() {
        let (source, out) = (root.join(format!("source{index}")), root.join("out"));
        sources(&source);
        for (path, text) in changes {
            write(&source, path, text);
        }
        let expected = (path.to_string(), reason.to_string());
        assert_eq!(refused(&source, &out), expected);
        assert!(!out.exists(), "nothing written");
        assert!(matches!(
            nadir_cook::check(&source, &out, &Options::default()),
            Err(CookError::Config { path, reason }) if (&path, &reason) == (&expected.0, &expected.1)
        ));
    }
    // A folder of prefabs' folder is not one of prefabs.
    let (source, out) = (root.join("nested"), root.join("nested-out"));
    write(&source, "data/prefabs/costs/gems.csv", "id\na\n");
    write(&source, "data/prefabs/costs/gems.schema.jsonc", string);
    assert_eq!(
        cooked(&source, &out),
        [("data/prefabs/costs/gems".to_string(), true)]
    );
}

#[test]
fn a_wrong_table_leaves_its_job_and_those_that_refer_to_it_stale() {
    let root = dir("tables_check");
    let (source, out) = (root.join("source"), root.join("out"));
    sources(&source);
    cook(&source, &out).expect("a cook");
    write(&source, "data/weapons/Guns.csv", GUNS.replace("4", "-4"));
    let states: Vec<JobState> = nadir_cook::check(
        &source,
        &out,
        &Options {
            force: false,
            cooker: "test".to_string(),
        },
    )
    .expect("a check")
    .jobs
    .iter()
    .map(|job| job.state)
    .collect();
    assert_eq!(states, [JobState::Stale, JobState::Fresh, JobState::Stale]);
    // `hulls` comes first and reads it, but the error names what is wrong.
    assert_eq!(
        refused(&source, &out),
        (
            "data/weapons/Guns.csv".to_string(),
            "line 2, column `damage`: `-4` is less than the `min`, 0".to_string()
        )
    );
}
