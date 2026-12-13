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

//! The cook's report: the hand-made lines in `tests/cook_report/`, each
//! record written and read back, and every line the reader refuses.

use nadir_codec::cook_report::{
    self, ErrorKind, Input, Job, Kind, MAX_LINE_BYTES, Record, Role, Run, State, VERSION,
};
use nadir_codec::{CodecError, Limits, json};

fn vector(name: &str) -> String {
    let path = format!("{}/tests/cook_report/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn read(line: &str) -> Result<Record, CodecError> {
    cook_report::read(line, Limits::default())
}

fn job(name: &str, kind: Kind, state: State, inputs: &[(&str, Role)]) -> Record {
    Record::Job(Job {
        name: name.to_string(),
        kind,
        state,
        inputs: inputs
            .iter()
            .map(|&(path, role)| Input {
                path: path.to_string(),
                role,
            })
            .collect(),
    })
}

/// The error of a line that is not a record, at `at`.
fn refused(at: &str, kind: ErrorKind) -> Result<Record, CodecError> {
    Err(CodecError::CookReport {
        at: at.to_string(),
        kind,
    })
}

/// The jobs of the hand-made report's runs, each in the state given.
fn jobs(states: [State; 7]) -> Vec<Record> {
    let [fonts, sprites, music, sfx, actions, gem, field] = states;
    vec![
        job(
            "atlas/fonts",
            Kind::Atlas,
            fonts,
            &[
                ("fonts/body.fnt", Role::Font),
                ("fonts/body_0.png", Role::Page),
            ],
        ),
        job(
            "atlas/sprites",
            Kind::Atlas,
            sprites,
            &[
                ("sprites/atlas.jsonc", Role::Group),
                ("sprites/Gem.json", Role::Export),
                ("sprites/Gem.png", Role::Sheet),
                ("sprites/rock.png", Role::Image),
                ("sprites/rock.sprite.jsonc", Role::Sidecar),
            ],
        ),
        job(
            "audio/music/field",
            Kind::Sound,
            music,
            &[("audio/music/field.wav", Role::Music)],
        ),
        job(
            "audio/sfx/gem",
            Kind::Sound,
            sfx,
            &[
                ("audio/sfx/gem.sound.jsonc", Role::Sidecar),
                ("audio/sfx/gem.wav", Role::Sound),
            ],
        ),
        job(
            "data/input/actions",
            Kind::Data,
            actions,
            &[("data/input/actions.jsonc", Role::Data)],
        ),
        job(
            "data/prefabs/gem",
            Kind::Data,
            gem,
            &[("data/prefabs/gem.jsonc", Role::Prefab)],
        ),
        job(
            "ldtk/levels/field",
            Kind::Levels,
            field,
            &[
                ("data/prefabs/gem.jsonc", Role::Prefab),
                ("levels/field.ldtk", Role::Project),
                ("levels/field/Field.ldtkl", Role::Level),
                ("tiles/ground.png", Role::Tileset),
                ("tiles/ground.sprite.jsonc", Role::Sidecar),
            ],
        ),
    ]
}

/// What `watch.jsonl` holds: a watch's report of a cook, a cook that
/// failed and the check that followed it, and a check that failed before
/// it knew its jobs.
fn watch() -> Vec<Record> {
    use State::{Cooked, Failed, Fresh, Stale};
    let skipped = Record::Skipped {
        path: "Read Me.txt".to_string(),
        reason: "no pipeline cooks it".to_string(),
    };
    let mut records = vec![
        Record::Report {
            version: 1,
            cook: "nadir-cook 0.5.0".to_string(),
        },
        Record::Start { run: Run::Cook },
    ];
    records.extend(jobs([Fresh, Cooked, Fresh, Cooked, Fresh, Fresh, Cooked]));
    records.extend([
        skipped.clone(),
        Record::Warning {
            message: "`sprites/rock.png` has gAMA chunks, which the cook ignores".to_string(),
        },
        Record::End { ok: true },
        Record::Start { run: Run::Cook },
        Record::Failed {
            path: Some("data/prefabs/gem.jsonc".to_string()),
            message: "`data/prefabs/gem.jsonc`: JSON error at line 4, column 3: a \"string\" of \
                      2 × 2\tand a \\"
                .to_string(),
        },
    ]);
    records.extend(jobs([Fresh, Fresh, Fresh, Fresh, Stale, Failed, Stale]));
    records.extend([
        skipped,
        Record::End { ok: false },
        Record::Start { run: Run::Check },
        Record::Failed {
            path: None,
            message: "the output folder `target/cooked` and the source folder `assets` must not \
                      hold each other"
                .to_string(),
        },
        Record::End { ok: false },
    ]);
    records
}

#[test]
fn the_hand_made_report_of_a_watch_reads_as_its_records() {
    let text = vector("watch.jsonl");
    let read: Vec<Record> = text
        .lines()
        .map(|line| read(line).unwrap_or_else(|error| panic!("{line}: {error}")))
        .collect();
    assert_eq!(read, watch());
}

#[test]
fn each_hand_made_line_is_what_its_record_writes() {
    let text = vector("watch.jsonl");
    let written: String = watch()
        .iter()
        .map(|record| cook_report::write(record).expect("a record that can be written"))
        .collect();
    assert_eq!(written, text);
}

#[test]
fn each_record_reads_back_as_written() {
    let mut records = watch();
    records.extend([
        Record::Report {
            version: VERSION,
            cook: String::new(),
        },
        Record::Start { run: Run::Check },
        job("data/empty", Kind::Data, State::Stale, &[]),
        Record::Warning {
            message: "line\nbreaks\r, a NUL \u{0}, 日本語 and 𝄞".to_string(),
        },
        Record::Skipped {
            path: "a/b c/d.e~".to_string(),
            reason: String::new(),
        },
        Record::Failed {
            path: None,
            message: String::new(),
        },
    ]);
    for record in records {
        let line = cook_report::write(&record).expect("a record that can be written");
        assert!(line.ends_with('\n'), "{line}");
        assert_eq!(line.matches('\n').count(), 1, "one line: {line}");
        assert_eq!(read(&line), Ok(record), "{line}");
    }
}

#[test]
fn a_line_is_read_with_or_without_its_line_break() {
    let end = Record::End { ok: true };
    for line in [
        "{\"type\":\"end\",\"ok\":true}",
        "{\"type\":\"end\",\"ok\":true}\n",
        "{\"type\":\"end\",\"ok\":true}\r\n",
        "{\"type\":\"end\",\"ok\":true}\r",
    ] {
        assert_eq!(read(line), Ok(end.clone()), "{line:?}");
    }
    // One line break is the line's own; a second is not, and nor is text
    // after it.
    assert!(matches!(
        read("{\"type\":\"end\",\"ok\":true}\n{}"),
        Err(CodecError::Json { .. })
    ));
}

#[test]
fn members_are_read_in_any_order_with_jsonc_s_comments() {
    let line = r#" { "inputs": [ { "role": "image", "path": "a/b.png" }, ], "state": "fresh",
        /* the job */ "name": "atlas/a", "kind": "atlas", "type": "job" } "#;
    assert_eq!(
        read(line),
        Ok(job(
            "atlas/a",
            Kind::Atlas,
            State::Fresh,
            &[("a/b.png", Role::Image)]
        ))
    );
}

#[test]
fn a_line_longer_than_the_limit_is_refused_before_it_is_parsed() {
    let record = "{\"type\":\"end\",\"ok\":true}";
    // Padded with spaces, which JSON allows, to the limit: read.
    let at_limit = format!("{record}{}", " ".repeat(MAX_LINE_BYTES - record.len()));
    assert_eq!(at_limit.len(), MAX_LINE_BYTES);
    assert_eq!(read(&at_limit), Ok(Record::End { ok: true }));
    // Its line break does not count.
    assert_eq!(
        read(&format!("{at_limit}\r\n")),
        Ok(Record::End { ok: true })
    );
    // A byte more is refused, even when it is not JSON at all.
    assert_eq!(
        read(&format!("{at_limit} ")),
        refused(
            "",
            ErrorKind::TooLong {
                limit: MAX_LINE_BYTES
            }
        )
    );
    assert_eq!(
        read(&"\u{0}".repeat(MAX_LINE_BYTES + 1)),
        refused(
            "",
            ErrorKind::TooLong {
                limit: MAX_LINE_BYTES
            }
        )
    );
}

#[test]
fn the_limits_bound_what_is_read() {
    let line = r#"{"type":"job","name":"a/b","kind":"atlas","state":"fresh","inputs":[{"path":"a","role":"image"},{"path":"b","role":"image"}]}"#;
    let limits = |max_entries| Limits {
        max_entries,
        ..Limits::default()
    };
    // The job's object has five members; its inputs two.
    assert!(cook_report::read(line, limits(5)).is_ok());
    assert!(matches!(
        cook_report::read(line, limits(4)),
        Err(CodecError::Json {
            kind: json::ErrorKind::TooManyEntries { limit: 4 },
            ..
        })
    ));
    let long = Limits {
        max_string_bytes: 3,
        ..Limits::default()
    };
    assert!(matches!(
        cook_report::read(r#"{"type":"warning","message":"four"}"#, long),
        Err(CodecError::Json {
            kind: json::ErrorKind::StringTooLong { limit: 3 },
            ..
        })
    ));
}

#[test]
fn what_is_not_json_is_a_json_error() {
    for line in ["", "not json", "{", "{\"type\":\"end\",\"ok\":true,}x"] {
        assert!(
            matches!(read(line), Err(CodecError::Json { line: 1, .. })),
            "{line:?}: {:?}",
            read(line)
        );
    }
}

#[test]
fn a_line_or_an_input_that_is_not_an_object_is_refused() {
    for line in ["[]", "\"job\"", "null", "1"] {
        assert_eq!(read(line), refused("", ErrorKind::NotAnObject), "{line}");
    }
    assert_eq!(
        read(
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"path":"a","role":"data"},"b"]}"#
        ),
        refused("inputs[1]", ErrorKind::NotAnObject)
    );
}

#[test]
fn each_missing_member_is_named() {
    let cases = [
        (r#"{"version":1,"cook":""}"#, "type"),
        (r#"{"type":"report","cook":""}"#, "version"),
        (r#"{"type":"report","version":1}"#, "cook"),
        (r#"{"type":"start"}"#, "run"),
        (
            r#"{"type":"job","kind":"data","state":"fresh","inputs":[]}"#,
            "name",
        ),
        (
            r#"{"type":"job","name":"a","state":"fresh","inputs":[]}"#,
            "kind",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","inputs":[]}"#,
            "state",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh"}"#,
            "inputs",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"role":"data"}]}"#,
            "inputs[0].path",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"path":"a"}]}"#,
            "inputs[0].role",
        ),
        (r#"{"type":"skipped","reason":""}"#, "path"),
        (r#"{"type":"skipped","path":"a"}"#, "reason"),
        (r#"{"type":"warning"}"#, "message"),
        (r#"{"type":"failed","message":""}"#, "path"),
        (r#"{"type":"failed","path":null}"#, "message"),
        (r#"{"type":"end"}"#, "ok"),
    ];
    for (line, at) in cases {
        assert_eq!(read(line), refused(at, ErrorKind::Missing), "{line}");
    }
}

#[test]
fn a_member_the_record_does_not_have_is_named_and_quoted() {
    assert_eq!(
        read(r#"{"type":"end","ok":true,"seconds":1}"#),
        refused("seconds", ErrorKind::Unknown)
    );
    assert_eq!(
        read(r#"{"type":"failed","path":null,"message":"","Path":"a"}"#),
        refused("Path", ErrorKind::Unknown)
    );
    assert_eq!(
        read(
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"path":"a","role":"data","hash":1}]}"#
        ),
        refused("inputs[0].hash", ErrorKind::Unknown)
    );
    // A long name is cut after 64 characters.
    let long = "é".repeat(100);
    let line = format!(r#"{{"type":"end","ok":true,"{long}":1}}"#);
    assert_eq!(
        read(&line),
        refused(&format!("{}…", "é".repeat(64)), ErrorKind::Unknown)
    );
}

#[test]
fn a_member_of_the_wrong_type_is_named() {
    let string = ErrorKind::WrongType {
        expected: "a string",
    };
    let cases = [
        (r#"{"type":5}"#, "type", string.clone()),
        (
            r#"{"type":"report","version":"1","cook":""}"#,
            "version",
            ErrorKind::WrongType {
                expected: "a whole number",
            },
        ),
        (
            r#"{"type":"report","version":1.5,"cook":""}"#,
            "version",
            ErrorKind::WrongType {
                expected: "a whole number",
            },
        ),
        (
            r#"{"type":"report","version":1,"cook":null}"#,
            "cook",
            string.clone(),
        ),
        (r#"{"type":"start","run":0}"#, "run", string.clone()),
        (
            r#"{"type":"job","name":["a"],"kind":"data","state":"fresh","inputs":[]}"#,
            "name",
            string.clone(),
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":{}}"#,
            "inputs",
            ErrorKind::WrongType {
                expected: "an array",
            },
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"path":"a","role":1}]}"#,
            "inputs[0].role",
            string.clone(),
        ),
        (
            r#"{"type":"skipped","path":"a","reason":false}"#,
            "reason",
            string.clone(),
        ),
        (
            r#"{"type":"warning","message":{}}"#,
            "message",
            string.clone(),
        ),
        (
            r#"{"type":"failed","path":7,"message":""}"#,
            "path",
            string.clone(),
        ),
        (
            r#"{"type":"end","ok":"true"}"#,
            "ok",
            ErrorKind::WrongType {
                expected: "`true` or `false`",
            },
        ),
        (
            r#"{"type":"end","ok":null}"#,
            "ok",
            ErrorKind::WrongType {
                expected: "`true` or `false`",
            },
        ),
    ];
    for (line, at, kind) in cases {
        assert_eq!(read(line), refused(at, kind), "{line}");
    }
}

#[test]
fn a_type_or_a_name_that_is_not_known_is_refused() {
    assert_eq!(
        read(r#"{"type":"jobs"}"#),
        refused("type", ErrorKind::UnknownRecord)
    );
    assert_eq!(
        read(r#"{"type":"Job"}"#),
        refused("type", ErrorKind::UnknownRecord)
    );
    let cases = [
        (r#"{"type":"start","run":"build"}"#, "run"),
        (
            r#"{"type":"job","name":"a","kind":"image","state":"fresh","inputs":[]}"#,
            "kind",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"Fresh","inputs":[]}"#,
            "state",
        ),
        (
            r#"{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{"path":"a","role":"png"}]}"#,
            "inputs[0].role",
        ),
    ];
    for (line, at) in cases {
        assert_eq!(read(line), refused(at, ErrorKind::UnknownName), "{line}");
    }
    // Every name of each is read.
    for run in Run::ALL {
        let line = format!(r#"{{"type":"start","run":"{}"}}"#, run.name());
        assert_eq!(read(&line), Ok(Record::Start { run }));
    }
    for kind in Kind::ALL {
        for state in State::ALL {
            for role in Role::ALL {
                let record = job("a/b", kind, state, &[("c", role)]);
                let line = cook_report::write(&record).expect("a record");
                assert_eq!(read(&line), Ok(record));
            }
        }
    }
}

#[test]
fn versions_from_1_to_the_newest_are_read_and_others_refused() {
    let report = |version: &str| format!(r#"{{"type":"report","version":{version},"cook":"c"}}"#);
    assert_eq!(VERSION, 1);
    assert_eq!(
        read(&report("1")),
        Ok(Record::Report {
            version: 1,
            cook: "c".to_string()
        })
    );
    for version in ["2", "4294967296", "9223372036854775807"] {
        let found: i64 = version.parse().expect("a number");
        assert_eq!(
            read(&report(version)),
            refused("version", ErrorKind::NewerVersion { found }),
            "{version}"
        );
    }
    for version in ["0", "-1", "-9223372036854775808"] {
        assert_eq!(
            read(&report(version)),
            refused("version", ErrorKind::BadVersion),
            "{version}"
        );
    }
}

#[test]
fn a_path_that_could_leave_the_folder_is_refused_wherever_it_is() {
    let bad = [
        "",
        "/etc/passwd",
        "a/",
        "a//b",
        ".",
        "..",
        "a/../../b",
        "a/./b",
        "a/.. /b",
        "a/b.",
        "a/b ",
        "C:b",
        "a\\b",
        "a\u{0}b",
        "a\u{7f}b",
        "a\u{85}b",
        "a\nb",
    ];
    for path in bad {
        assert!(!cook_report::is_path(path), "{path:?}");
        let text = json::to_string_compact(&json::Value::String(path.to_string()));
        let lines = [
            (
                format!(
                    r#"{{"type":"job","name":{text},"kind":"data","state":"fresh","inputs":[]}}"#
                ),
                "name",
            ),
            (
                format!(
                    r#"{{"type":"job","name":"a","kind":"data","state":"fresh","inputs":[{{"path":"a","role":"data"}},{{"path":{text},"role":"data"}}]}}"#
                ),
                "inputs[1].path",
            ),
            (
                format!(r#"{{"type":"skipped","path":{text},"reason":""}}"#),
                "path",
            ),
            (
                format!(r#"{{"type":"failed","path":{text},"message":""}}"#),
                "path",
            ),
        ];
        for (line, at) in lines {
            assert_eq!(read(&line), refused(at, ErrorKind::BadPath), "{line}");
        }
    }
    for good in [
        "a",
        "Read Me.txt",
        "a/b/c.png",
        ".hidden/a",
        "a/.b",
        "a b/c",
        "日本/語",
    ] {
        assert!(cook_report::is_path(good), "{good:?}");
    }
}

#[test]
fn the_writer_refuses_what_the_reader_would() {
    let write = |record: &Record| cook_report::write(record);
    for version in [0, VERSION + 1, u32::MAX] {
        assert_eq!(
            write(&Record::Report {
                version,
                cook: String::new()
            }),
            Err(CodecError::CookReport {
                at: "version".to_string(),
                kind: ErrorKind::BadVersion
            }),
            "{version}"
        );
    }
    let bad_path = |at: &str| {
        Err(CodecError::CookReport {
            at: at.to_string(),
            kind: ErrorKind::BadPath,
        })
    };
    assert_eq!(
        write(&job("../a", Kind::Data, State::Fresh, &[])),
        bad_path("name")
    );
    assert_eq!(
        write(&job(
            "a",
            Kind::Data,
            State::Fresh,
            &[("a", Role::Data), ("b:c", Role::Data)]
        )),
        bad_path("inputs[1].path")
    );
    assert_eq!(
        write(&Record::Skipped {
            path: "/a".to_string(),
            reason: String::new()
        }),
        bad_path("path")
    );
    assert_eq!(
        write(&Record::Failed {
            path: Some("a\\b".to_string()),
            message: String::new()
        }),
        bad_path("path")
    );
}

#[test]
fn an_error_says_where_it_is() {
    assert_eq!(
        read("[]").expect_err("not an object").to_string(),
        "cook report error in the line: not an object"
    );
    assert_eq!(
        read(r#"{"type":"start","run":"build"}"#)
            .expect_err("not a run")
            .to_string(),
        "cook report error at `run`: not one of the names it takes"
    );
    assert_eq!(
        read(r#"{"type":"report","version":2,"cook":""}"#)
            .expect_err("too new")
            .to_string(),
        "cook report error at `version`: version 2 is newer than 1, the newest this reader takes"
    );
}
