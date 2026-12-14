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

//! The diagnostics channel: the hand-made lines in `tests/diagnostics/`,
//! each record written and read back, and every line the readers refuse.

use std::num::{NonZeroU32, NonZeroU64};

use nadir_codec::diagnostics::{
    self, Category, Control, EntityId, ErrorKind, Finding, Log, MAX_LABEL_BYTES, MAX_LINE_BYTES,
    MAX_MESSAGE_BYTES, MAX_NAME_BYTES, MAX_WHOLE, Metrics, Record, Severity, VERSION,
};
use nadir_codec::json::{self, Value};
use nadir_codec::{CodecError, Limits};
use nadir_core::log::Level;

fn vector(name: &str) -> String {
    let path = format!("{}/tests/diagnostics/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn read(line: &str) -> Result<Record, CodecError> {
    diagnostics::read(line, Limits::default())
}

fn read_control(line: &str) -> Result<Control, CodecError> {
    diagnostics::read_control(line, Limits::default())
}

/// The error of a line refused at `at`.
fn refused(at: &str, kind: ErrorKind) -> CodecError {
    CodecError::Diagnostics {
        at: at.to_string(),
        kind,
    }
}

fn count(count: u32) -> NonZeroU32 {
    NonZeroU32::new(count).expect("the vectors' counts and generations start at 1")
}

fn log(tick: u64, level: Level, target: &str, message: &str) -> Record {
    Record::Log(Log {
        tick,
        level,
        target: target.to_string(),
        message: message.to_string(),
    })
}

fn finding(
    tick: u64,
    category: Category,
    check: &str,
    level: Severity,
    entity: Option<(u32, u32, Option<u64>)>,
    found: u32,
    message: &str,
) -> Record {
    Record::Finding(Finding {
        tick,
        category,
        check: check.to_string(),
        level,
        entity: entity.map(|(index, generation, save_id)| EntityId {
            index,
            generation: count(generation),
            save_id,
        }),
        count: count(found),
        message: message.to_string(),
    })
}

/// Metrics of `tick`, the counts in `small` and the larger numbers in
/// `whole`, each in the order of the format's members.
fn metrics(tick: u64, small: [u32; 6], whole: [u64; 6]) -> Record {
    let [frames, ticks, entities, draw_calls, sprites, voices] = small;
    let [
        frame_mean,
        frame_max,
        tick_mean,
        tick_max,
        allocations,
        allocations_max,
    ] = whole;
    let mut metrics = Metrics::default();
    metrics.tick = tick;
    metrics.frames = frames;
    metrics.ticks = ticks;
    metrics.frame_us_mean = frame_mean;
    metrics.frame_us_max = frame_max;
    metrics.tick_us_mean = tick_mean;
    metrics.tick_us_max = tick_max;
    metrics.entities = entities;
    metrics.draw_calls = draw_calls;
    metrics.sprites = sprites;
    metrics.voices = voices;
    metrics.allocations = allocations;
    metrics.allocations_max = allocations_max;
    Record::Metrics(metrics)
}

/// What `session.jsonl` holds: a game's first line, a log record of each
/// level, a finding of each category, metrics, and drops.
fn session() -> Vec<Record> {
    use Category::{Assets, Audio, Game, Hierarchy, Paths, Runtime, Timing};
    use Severity::{Error, Info, Warn};
    let top = u32::MAX;
    vec![
        Record::Diagnostics {
            version: 1,
            game: "Sandbox".to_string(),
            engine: "nadir 0.5.0".to_string(),
        },
        log(
            0,
            Level::Info,
            "nadir::app",
            "the window is open: 1280 × 720",
        ),
        log(0, Level::Debug, "nadir_render::batch", "3 batches"),
        log(
            12,
            Level::Trace,
            "sandbox",
            "a \"quoted\" word, a tab\there, a backslash \\ and a line\nbreak",
        ),
        log(
            40,
            Level::Warn,
            "nadir_assets",
            "`sprites/gem.qoi` failed: not found",
        ),
        log(41, Level::Error, "nadir_audio::mixer", "the device is lost"),
        finding(
            60,
            Runtime,
            "transform_not_finite",
            Error,
            Some((12, 3, Some((1 << 62) + 1))),
            1,
            "its position is (NaN, 40)",
        ),
        finding(
            61,
            Hierarchy,
            "parent_loop",
            Error,
            Some((7, 1, None)),
            2,
            "its parents loop",
        ),
        finding(
            62,
            Assets,
            "placeholder_shown",
            Warn,
            None,
            4,
            "`sprites/gem.qoi` shows its placeholder",
        ),
        finding(
            63,
            Timing,
            "frame_hitch",
            Warn,
            None,
            1,
            "a frame took 212 ms",
        ),
        finding(
            64,
            Audio,
            "voice_stolen",
            Info,
            None,
            3,
            "a voice of priority 128 was taken for one of 192",
        ),
        finding(
            65,
            Paths,
            "path_not_found",
            Info,
            Some((0, 1, Some(0))),
            1,
            "no path from (3, 4) to (40, 2)",
        ),
        finding(
            66,
            Game,
            "ammo2_below_zero",
            Error,
            Some((top, top, Some(MAX_WHOLE))),
            top,
            "",
        ),
        metrics(
            120,
            [60, 60, 214, 9, 180, 3],
            [16_650, 17_012, 412, 980, 0, 0],
        ),
        metrics(0, [0; 6], [0; 6]),
        metrics(MAX_WHOLE, [top; 6], [MAX_WHOLE; 6]),
        Record::Dropped {
            total: NonZeroU64::MIN,
        },
        Record::Dropped {
            total: NonZeroU64::new(MAX_WHOLE).expect("not 0"),
        },
    ]
}

/// What `control.jsonl` holds: a studio's first line, each category set,
/// a check turned off and on, and the log's levels.
fn settings() -> Vec<Control> {
    let category = |category, on, level| Control::Category {
        category,
        on,
        level,
    };
    let target = |target: &str, level| Control::TargetLevel {
        target: target.to_string(),
        level,
    };
    vec![
        Control::Studio {
            version: 1,
            studio: "nadir-studio 0.5.0".to_string(),
        },
        category(Category::Runtime, true, Severity::Info),
        category(Category::Hierarchy, true, Severity::Warn),
        category(Category::Assets, true, Severity::Error),
        category(Category::Timing, false, Severity::Warn),
        category(Category::Audio, false, Severity::Info),
        category(Category::Paths, true, Severity::Info),
        category(Category::Game, true, Severity::Error),
        Control::Check {
            name: "frame_hitch".to_string(),
            on: false,
        },
        Control::Check {
            name: "frame_hitch".to_string(),
            on: true,
        },
        Control::LogLevel(Level::Debug),
        Control::LogLevel(Level::Error),
        target("nadir_render::batch", Some(Level::Trace)),
        target("sandbox", Some(Level::Warn)),
        target("nadir_render::batch", None),
    ]
}

/// `line`'s object with its member `name` replaced by `value`, or taken
/// out with `None`; a name of the form `entity.index` reaches into the
/// entity.
fn edited(line: &str, name: &str, value: Option<Value>) -> String {
    fn edit(members: &mut Vec<(String, Value)>, path: &[&str], value: Option<Value>) {
        let place = members
            .iter()
            .position(|(key, _)| key == path[0])
            .unwrap_or_else(|| panic!("no member {}", path[0]));
        if path.len() > 1 {
            let Value::Object(inner) = &mut members[place].1 else {
                panic!("{} is not an object", path[0]);
            };
            edit(inner, &path[1..], value);
        } else if let Some(value) = value {
            members[place].1 = value;
        } else {
            members.remove(place);
        }
    }
    let mut object = json::parse(line, Limits::default()).expect("a vector's line is JSON");
    let Value::Object(members) = &mut object else {
        panic!("not an object: {line}");
    };
    let path: Vec<&str> = name.split('.').collect();
    edit(members, &path, value);
    json::to_string_compact(&object)
}

/// Each member of `line` but `type`, with where it is: such as `count`
/// or `entity.generation`.
fn members_of(line: &str) -> Vec<String> {
    let object = json::parse(line, Limits::default()).expect("a vector's line is JSON");
    let members = object.as_object().expect("a vector's line is an object");
    let mut names = Vec::new();
    for (name, value) in members {
        if name == "type" {
            continue;
        }
        names.push(name.clone());
        if let Some(inner) = value.as_object() {
            names.extend(inner.iter().map(|(inner, _)| format!("{name}.{inner}")));
        }
    }
    names
}

#[test]
fn the_hand_made_session_reads_as_its_records() {
    let text = vector("session.jsonl");
    let read: Vec<Record> = text.lines().map(|line| read(line).unwrap()).collect();
    assert_eq!(read, session());
}

#[test]
fn the_hand_made_settings_read_as_their_records() {
    let text = vector("control.jsonl");
    let read: Vec<Control> = text
        .lines()
        .map(|line| read_control(line).unwrap())
        .collect();
    assert_eq!(read, settings());
}

#[test]
fn each_hand_made_line_is_what_its_record_writes() {
    let written: String = session()
        .iter()
        .map(|record| diagnostics::write(record).unwrap())
        .collect();
    assert_eq!(written, vector("session.jsonl"));
    let written: String = settings()
        .iter()
        .map(|control| diagnostics::write_control(control).unwrap())
        .collect();
    assert_eq!(written, vector("control.jsonl"));
}

#[test]
fn each_record_reads_back_as_written() {
    let mut records = session();
    records.extend([
        Record::Diagnostics {
            version: VERSION,
            game: String::new(),
            engine: "日本語 \u{0} 𝄞".to_string(),
        },
        log(
            7,
            Level::Info,
            "a::b_1::C",
            "line\nbreaks\r, a NUL \u{0}, \u{1f} \u{7f} 日本語 and 𝄞",
        ),
    ]);
    for record in records {
        let line = diagnostics::write(&record).unwrap();
        assert!(line.ends_with('\n'), "{line}");
        assert_eq!(line.matches('\n').count(), 1, "one line: {line}");
        assert_eq!(read(&line), Ok(record), "{line}");
    }
    for control in settings() {
        let line = diagnostics::write_control(&control).unwrap();
        assert_eq!(line.matches('\n').count(), 1, "one line: {line}");
        assert_eq!(read_control(&line), Ok(control), "{line}");
    }
}

#[test]
fn the_longest_records_fit_a_line() {
    // `\u{1}` escapes to six bytes, as many as any character takes.
    let message = "\u{1}".repeat(MAX_MESSAGE_BYTES);
    let label = "\u{1}".repeat(MAX_LABEL_BYTES);
    let name = format!("a{}", "_".repeat(MAX_NAME_BYTES - 1));
    let target = format!("a{}", "_".repeat(255));
    let top = u32::MAX;
    // Each record, and the bytes its escaped texts take alone.
    let records = [
        (
            Record::Diagnostics {
                version: VERSION,
                game: label.clone(),
                engine: label,
            },
            2 * 6 * MAX_LABEL_BYTES,
        ),
        (
            log(MAX_WHOLE, Level::Trace, &target, &message),
            6 * MAX_MESSAGE_BYTES + target.len(),
        ),
        (
            finding(
                MAX_WHOLE,
                Category::Hierarchy,
                &name,
                Severity::Error,
                Some((top, top, Some(MAX_WHOLE))),
                top,
                &message,
            ),
            6 * MAX_MESSAGE_BYTES + name.len(),
        ),
    ];
    for (record, texts) in records {
        let line = diagnostics::write(&record).unwrap();
        let bytes = line.len() - 1;
        assert!(bytes > texts, "{bytes} bytes, the texts' {texts}");
        assert!(bytes <= MAX_LINE_BYTES, "{bytes} bytes");
        assert_eq!(read(&line), Ok(record));
    }
}

#[test]
fn a_line_is_read_with_or_without_its_line_break() {
    let total = Record::Dropped {
        total: NonZeroU64::new(3).unwrap(),
    };
    for line in [
        "{\"type\":\"dropped\",\"total\":3}",
        "{\"type\":\"dropped\",\"total\":3}\n",
        "{\"type\":\"dropped\",\"total\":3}\r\n",
        "{\"type\":\"dropped\",\"total\":3}\r",
    ] {
        assert_eq!(read(line), Ok(total.clone()), "{line:?}");
    }
    assert_eq!(
        read_control("{\"type\":\"check\",\"name\":\"a\",\"on\":true}\r\n"),
        Ok(Control::Check {
            name: "a".to_string(),
            on: true
        })
    );
    // One line break is the line's own; a second is not, and nor is text
    // after it.
    assert!(matches!(
        read("{\"type\":\"dropped\",\"total\":3}\n{}"),
        Err(CodecError::Json { .. })
    ));
}

#[test]
fn members_are_read_in_any_order_with_jsonc_s_comments() {
    let line = r#" { "count": 2, "message": "m", /* the first */ "entity": { "save_id": null,
        "generation": 1, "index": 7, }, "level": "error", "check": "parent_loop",
        "category": "hierarchy", "tick": 61, "type": "finding", } "#;
    assert_eq!(
        read(line),
        Ok(finding(
            61,
            Category::Hierarchy,
            "parent_loop",
            Severity::Error,
            Some((7, 1, None)),
            2,
            "m"
        ))
    );
    let line = r#"{ "level": null, // dropped
        "target": "sandbox", "type": "log" }"#;
    assert_eq!(
        read_control(line),
        Ok(Control::TargetLevel {
            target: "sandbox".to_string(),
            level: None
        })
    );
}

#[test]
fn a_line_longer_than_the_limit_is_refused_before_it_is_parsed() {
    let record = "{\"type\":\"dropped\",\"total\":3}";
    let total = Record::Dropped {
        total: NonZeroU64::new(3).unwrap(),
    };
    // Padded with spaces, which JSON allows, to the limit: read.
    let at_limit = format!("{record}{}", " ".repeat(MAX_LINE_BYTES - record.len()));
    assert_eq!(at_limit.len(), MAX_LINE_BYTES);
    assert_eq!(read(&at_limit), Ok(total.clone()));
    // Its line break does not count.
    assert_eq!(read(&format!("{at_limit}\r\n")), Ok(total));
    // A byte more is refused, even when it is not JSON at all, by either
    // reader.
    let too_long = refused(
        "",
        ErrorKind::TooLong {
            limit: MAX_LINE_BYTES,
        },
    );
    assert_eq!(read(&format!("{at_limit} ")), Err(too_long.clone()));
    let not_json = "\u{0}".repeat(MAX_LINE_BYTES + 1);
    assert_eq!(read(&not_json), Err(too_long.clone()));
    assert_eq!(read_control(&not_json), Err(too_long));
}

#[test]
fn the_limits_bound_what_is_read() {
    let line = r#"{"type":"finding","tick":61,"category":"hierarchy","check":"parent_loop","level":"error","entity":{"index":7,"generation":1,"save_id":null},"count":2,"message":"m"}"#;
    let limits = |max_entries| Limits {
        max_entries,
        ..Limits::default()
    };
    // The finding's object has eight members; its entity three.
    assert!(diagnostics::read(line, limits(8)).is_ok());
    assert!(matches!(
        diagnostics::read(line, limits(7)),
        Err(CodecError::Json {
            kind: json::ErrorKind::TooManyEntries { limit: 7 },
            ..
        })
    ));
    let short = Limits {
        max_string_bytes: 3,
        ..Limits::default()
    };
    assert!(matches!(
        diagnostics::read_control(r#"{"type":"check","name":"four","on":true}"#, short),
        Err(CodecError::Json {
            kind: json::ErrorKind::StringTooLong { limit: 3 },
            ..
        })
    ));
}

#[test]
fn what_is_not_json_is_a_json_error() {
    for line in ["", "not json", "{", "{\"type\":\"dropped\",\"total\":1,}x"] {
        assert!(
            matches!(read(line), Err(CodecError::Json { line: 1, .. })),
            "{line:?}: {:?}",
            read(line)
        );
        assert!(
            matches!(read_control(line), Err(CodecError::Json { line: 1, .. })),
            "{line:?}"
        );
    }
}

#[test]
fn a_line_that_is_not_an_object_is_refused() {
    for line in ["[]", "1", "\"diagnostics\"", "null"] {
        assert_eq!(
            read(line),
            Err(refused("", ErrorKind::NotAnObject)),
            "{line}"
        );
        assert_eq!(
            read_control(line),
            Err(refused("", ErrorKind::NotAnObject)),
            "{line}"
        );
    }
}

#[test]
fn each_missing_member_is_named() {
    let text = vector("session.jsonl");
    for line in text.lines() {
        for name in members_of(line) {
            let without = edited(line, &name, None);
            assert_eq!(
                read(&without),
                Err(refused(&name, ErrorKind::Missing)),
                "{without}"
            );
        }
        let untyped = edited(line, "type", None);
        assert_eq!(read(&untyped), Err(refused("type", ErrorKind::Missing)));
    }
    let text = vector("control.jsonl");
    for line in text.lines() {
        for name in members_of(line) {
            let without = edited(line, &name, None);
            assert_eq!(
                read_control(&without),
                Err(refused(&name, ErrorKind::Missing)),
                "{without}"
            );
        }
    }
}

#[test]
fn a_member_the_record_does_not_have_is_named_and_quoted() {
    assert_eq!(
        read(r#"{"type":"dropped","total":1,"extra":true}"#),
        Err(refused("extra", ErrorKind::Unknown))
    );
    assert_eq!(
        read(
            r#"{"type":"finding","tick":1,"category":"game","check":"a","level":"info","entity":{"index":1,"generation":1,"save_id":null,"slot":2},"count":1,"message":""}"#
        ),
        Err(refused("entity.slot", ErrorKind::Unknown))
    );
    let long = "n".repeat(70);
    assert_eq!(
        read_control(&format!(
            r#"{{"type":"check","name":"a","on":true,"{long}":1}}"#
        )),
        Err(refused(&format!("{}…", "n".repeat(64)), ErrorKind::Unknown))
    );
    // The game's records and the studio's are read apart: a line of one
    // is not a record of the other.
    assert_eq!(
        read_control(r#"{"type":"log","tick":0,"level":"info","target":"a","message":""}"#),
        Err(refused("tick", ErrorKind::Unknown))
    );
    assert_eq!(
        read(r#"{"type":"log","target":null,"level":"info"}"#),
        Err(refused("tick", ErrorKind::Missing))
    );
}

#[test]
fn a_member_of_the_wrong_type_is_named() {
    let string = || Some(Value::String("1".to_string()));
    let whole = ErrorKind::WrongType {
        expected: "a whole number",
    };
    let a_string = ErrorKind::WrongType {
        expected: "a string",
    };
    let a_bool = ErrorKind::WrongType {
        expected: "`true` or `false`",
    };
    let session = vector("session.jsonl");
    for line in session.lines() {
        for name in members_of(line) {
            let (value, kind) = match name.as_str() {
                "entity" => (
                    Some(Value::Int(1)),
                    ErrorKind::WrongType {
                        expected: "`null` or an object",
                    },
                ),
                "game" | "engine" | "level" | "target" | "message" | "category" | "check" => {
                    (Some(Value::Int(1)), a_string.clone())
                }
                _ => (string(), whole.clone()),
            };
            assert_eq!(
                read(&edited(line, &name, value)),
                Err(refused(&name, kind)),
                "{line}: {name}"
            );
        }
    }
    // A number written with a fraction or an exponent is not a whole one.
    for number in ["1.0", "1e2", "-0.5"] {
        let line = format!(r#"{{"type":"dropped","total":{number}}}"#);
        assert_eq!(read(&line), Err(refused("total", whole.clone())), "{line}");
    }
    let control = vector("control.jsonl");
    for line in control.lines() {
        for name in members_of(line) {
            let (value, kind) = match name.as_str() {
                "on" => (Some(Value::Int(1)), a_bool.clone()),
                "version" => (string(), whole.clone()),
                _ => (Some(Value::Bool(true)), a_string.clone()),
            };
            assert_eq!(
                read_control(&edited(line, &name, value)),
                Err(refused(&name, kind)),
                "{line}: {name}"
            );
        }
    }
    assert_eq!(
        read(r#"{"type":5}"#),
        Err(refused("type", a_string.clone()))
    );
}

#[test]
fn whole_numbers_outside_their_ranges_are_refused() {
    let to_u32 = "a whole number from 0 to 4294967295";
    let from_1_to_u32 = "a whole number from 1 to 4294967295";
    let to_whole = "a whole number from 0 to 9223372036854775807";
    let from_1 = "a whole number from 1 to 9223372036854775807";
    let session = vector("session.jsonl");
    let finding = session.lines().nth(6).unwrap();
    let metrics = session.lines().nth(13).unwrap();
    let dropped = session.lines().nth(16).unwrap();
    let cases = [
        (finding, "tick", -1, to_whole),
        (finding, "count", 0, from_1_to_u32),
        (finding, "count", 1 << 32, from_1_to_u32),
        (finding, "entity.index", -1, to_u32),
        (finding, "entity.index", 1 << 32, to_u32),
        (finding, "entity.generation", 0, from_1_to_u32),
        (finding, "entity.generation", 1 << 32, from_1_to_u32),
        (finding, "entity.save_id", -1, to_whole),
        (metrics, "frames", 1 << 32, to_u32),
        (metrics, "voices", -1, to_u32),
        (metrics, "allocations_max", -1, to_whole),
        (metrics, "frame_us_mean", i64::MIN, to_whole),
        (dropped, "total", 0, from_1),
        (dropped, "total", -1, from_1),
    ];
    for (line, name, number, expected) in cases {
        let line = edited(line, name, Some(Value::Int(number)));
        assert_eq!(
            read(&line),
            Err(refused(name, ErrorKind::OutOfRange { expected })),
            "{line}"
        );
    }
    // Each edge of each range is read.
    for (name, number) in [
        ("count", 1),
        ("count", i64::from(u32::MAX)),
        ("entity.index", 0),
        ("entity.generation", i64::from(u32::MAX)),
        ("entity.save_id", 0),
        ("tick", i64::MAX),
    ] {
        let line = edited(finding, name, Some(Value::Int(number)));
        assert!(read(&line).is_ok(), "{line}");
    }
    // Past `i64::MAX`, the JSON reader keeps a number as a fraction, which
    // is not a whole number.
    let line = edited(dropped, "total", None).replace('}', r#","total":9223372036854775808}"#);
    assert_eq!(
        read(&line),
        Err(refused(
            "total",
            ErrorKind::WrongType {
                expected: "a whole number"
            }
        ))
    );
}

#[test]
fn a_type_or_a_name_that_is_not_known_is_refused() {
    for line in [
        r#"{"type":"report","version":1,"cook":"c"}"#,
        r#"{"type":"studio","version":1,"studio":"s"}"#,
        r#"{"type":"Log"}"#,
    ] {
        assert_eq!(read(line), Err(refused("type", ErrorKind::UnknownRecord)));
    }
    for line in [
        r#"{"type":"diagnostics","version":1,"game":"g","engine":"e"}"#,
        r#"{"type":"metrics"}"#,
    ] {
        assert_eq!(
            read_control(line),
            Err(refused("type", ErrorKind::UnknownRecord))
        );
    }
    let session = vector("session.jsonl");
    let log = session.lines().nth(1).unwrap();
    let finding = session.lines().nth(6).unwrap();
    for (line, name, value) in [
        (log, "level", "WARN"),
        (log, "level", "warning"),
        (finding, "category", "Runtime"),
        (finding, "category", "network"),
        (finding, "level", "debug"),
        (finding, "level", "fatal"),
    ] {
        let line = edited(line, name, Some(Value::String(value.to_string())));
        assert_eq!(
            read(&line),
            Err(refused(name, ErrorKind::UnknownName)),
            "{line}"
        );
    }
    let control = vector("control.jsonl");
    for (line, name, value) in [
        (control.lines().nth(1).unwrap(), "name", "network"),
        (control.lines().nth(1).unwrap(), "level", "trace"),
        (control.lines().nth(10).unwrap(), "level", "verbose"),
    ] {
        let line = edited(line, name, Some(Value::String(value.to_string())));
        assert_eq!(
            read_control(&line),
            Err(refused(name, ErrorKind::UnknownName)),
            "{line}"
        );
    }
}

#[test]
fn versions_from_1_to_the_newest_are_read_and_others_refused() {
    let line = |version: &str| {
        format!(r#"{{"type":"diagnostics","version":{version},"game":"g","engine":"e"}}"#)
    };
    let control =
        |version: &str| format!(r#"{{"type":"studio","version":{version},"studio":"s"}}"#);
    assert!(read(&line(&VERSION.to_string())).is_ok());
    assert!(read_control(&control(&VERSION.to_string())).is_ok());
    for version in ["0", "-1", "-9223372036854775808"] {
        let bad = refused("version", ErrorKind::BadVersion);
        assert_eq!(read(&line(version)), Err(bad.clone()), "{version}");
        assert_eq!(read_control(&control(version)), Err(bad), "{version}");
    }
    for found in [i64::from(VERSION) + 1, 1 << 40, i64::MAX] {
        let newer = refused("version", ErrorKind::NewerVersion { found });
        assert_eq!(read(&line(&found.to_string())), Err(newer.clone()));
        assert_eq!(read_control(&control(&found.to_string())), Err(newer));
    }
    let not_whole = refused(
        "version",
        ErrorKind::WrongType {
            expected: "a whole number",
        },
    );
    assert_eq!(read(&line("1.0")), Err(not_whole.clone()));
    assert_eq!(read_control(&control("\"1\"")), Err(not_whole));
}

#[test]
fn a_check_s_name_or_a_target_the_format_does_not_take_is_refused() {
    let session = vector("session.jsonl");
    let log = session.lines().nth(1).unwrap();
    let finding = session.lines().nth(6).unwrap();
    let control = vector("control.jsonl");
    let check = control.lines().nth(8).unwrap();
    let target = control.lines().nth(12).unwrap();
    let longest_name = format!("a{}", "b".repeat(MAX_NAME_BYTES - 1));
    for name in [
        "",
        "Parent_loop",
        "2ammo",
        "_ammo",
        "parent loop",
        "game.ammo",
        "é",
    ] {
        let value = Some(Value::String(name.to_string()));
        assert_eq!(
            read(&edited(finding, "check", value.clone())),
            Err(refused("check", ErrorKind::BadName)),
            "{name:?}"
        );
        assert_eq!(
            read_control(&edited(check, "name", value)),
            Err(refused("name", ErrorKind::BadName)),
            "{name:?}"
        );
    }
    let too_long = Some(Value::String(format!("{longest_name}c")));
    assert_eq!(
        read(&edited(finding, "check", too_long)),
        Err(refused("check", ErrorKind::BadName))
    );
    assert!(read(&edited(finding, "check", Some(Value::String(longest_name)))).is_ok());
    let longest_target = format!("a{}", "_".repeat(255));
    for bad in [
        "",
        "a::",
        "::a",
        "a:b",
        "a b",
        "nadir-render",
        "a::::b",
        "é",
    ] {
        let value = Some(Value::String(bad.to_string()));
        assert_eq!(
            read(&edited(log, "target", value.clone())),
            Err(refused("target", ErrorKind::BadTarget)),
            "{bad:?}"
        );
        assert_eq!(
            read_control(&edited(target, "target", value)),
            Err(refused("target", ErrorKind::BadTarget)),
            "{bad:?}"
        );
    }
    let value = Some(Value::String(format!("{longest_target}_")));
    assert_eq!(
        read(&edited(log, "target", value)),
        Err(refused("target", ErrorKind::BadTarget))
    );
    assert!(read(&edited(log, "target", Some(Value::String(longest_target)))).is_ok());
}

#[test]
fn texts_longer_than_their_limits_are_refused() {
    let session = vector("session.jsonl");
    let first = session.lines().next().unwrap();
    let log = session.lines().nth(1).unwrap();
    let finding = session.lines().nth(6).unwrap();
    let studio = vector("control.jsonl").lines().next().unwrap().to_string();
    // Limits count bytes: `é` is two.
    let text = |bytes: usize| {
        let mut text = "é".repeat(bytes / 2);
        if bytes % 2 == 1 {
            text.push('e');
        }
        Some(Value::String(text))
    };
    for (line, name, limit) in [
        (first, "game", MAX_LABEL_BYTES),
        (first, "engine", MAX_LABEL_BYTES),
        (log, "message", MAX_MESSAGE_BYTES),
        (finding, "message", MAX_MESSAGE_BYTES),
    ] {
        assert!(read(&edited(line, name, text(limit))).is_ok(), "{name}");
        assert_eq!(
            read(&edited(line, name, text(limit + 1))),
            Err(refused(name, ErrorKind::TextTooLong { limit })),
            "{name}"
        );
    }
    let limit = MAX_LABEL_BYTES;
    assert!(read_control(&edited(&studio, "studio", text(limit))).is_ok());
    assert_eq!(
        read_control(&edited(&studio, "studio", text(limit + 1))),
        Err(refused("studio", ErrorKind::TextTooLong { limit }))
    );
}

#[test]
fn a_log_setting_needs_a_target_or_a_level() {
    assert_eq!(
        read_control(r#"{"type":"log","target":null,"level":null}"#),
        Err(refused(
            "level",
            ErrorKind::WrongType {
                expected: "a level's name, as `target` is `null`"
            }
        ))
    );
}

#[test]
fn the_writer_refuses_what_the_reader_would() {
    let write = |record: &Record| diagnostics::write(record);
    let write_control = |control: &Control| diagnostics::write_control(control);
    for version in [0, VERSION + 1] {
        assert_eq!(
            write(&Record::Diagnostics {
                version,
                game: String::new(),
                engine: String::new(),
            }),
            Err(refused("version", ErrorKind::BadVersion))
        );
        assert_eq!(
            write_control(&Control::Studio {
                version,
                studio: String::new(),
            }),
            Err(refused("version", ErrorKind::BadVersion))
        );
    }
    let label = "l".repeat(MAX_LABEL_BYTES + 1);
    let label_too_long = |at| {
        Err(refused(
            at,
            ErrorKind::TextTooLong {
                limit: MAX_LABEL_BYTES,
            },
        ))
    };
    assert_eq!(
        write(&Record::Diagnostics {
            version: 1,
            game: label.clone(),
            engine: String::new(),
        }),
        label_too_long("game")
    );
    assert_eq!(
        write(&Record::Diagnostics {
            version: 1,
            game: String::new(),
            engine: label.clone(),
        }),
        label_too_long("engine")
    );
    assert_eq!(
        write_control(&Control::Studio {
            version: 1,
            studio: label,
        }),
        label_too_long("studio")
    );
    let message = "m".repeat(MAX_MESSAGE_BYTES + 1);
    let message_too_long = Err(refused(
        "message",
        ErrorKind::TextTooLong {
            limit: MAX_MESSAGE_BYTES,
        },
    ));
    assert_eq!(
        write(&log(0, Level::Info, "a", &message)),
        message_too_long.clone()
    );
    let a_finding = |tick, check: &str, save_id, message: &str| {
        finding(
            tick,
            Category::Game,
            check,
            Severity::Info,
            Some((0, 1, save_id)),
            1,
            message,
        )
    };
    assert_eq!(write(&a_finding(0, "a", None, &message)), message_too_long);
    assert_eq!(
        write(&a_finding(0, "A", None, "")),
        Err(refused("check", ErrorKind::BadName))
    );
    assert_eq!(
        write_control(&Control::Check {
            name: "a b".to_string(),
            on: true,
        }),
        Err(refused("name", ErrorKind::BadName))
    );
    assert_eq!(
        write(&log(0, Level::Info, "a::", "")),
        Err(refused("target", ErrorKind::BadTarget))
    );
    assert_eq!(
        write_control(&Control::TargetLevel {
            target: String::new(),
            level: None,
        }),
        Err(refused("target", ErrorKind::BadTarget))
    );
    let past = MAX_WHOLE + 1;
    let out_of_range = |at: &str, expected| Err(refused(at, ErrorKind::OutOfRange { expected }));
    let to_whole = "a whole number from 0 to 9223372036854775807";
    assert_eq!(
        write(&log(past, Level::Info, "a", "")),
        out_of_range("tick", to_whole)
    );
    assert_eq!(
        write(&a_finding(past, "a", None, "")),
        out_of_range("tick", to_whole)
    );
    assert_eq!(
        write(&a_finding(0, "a", Some(past), "")),
        out_of_range("entity.save_id", to_whole)
    );
    assert_eq!(
        write(&Record::Dropped {
            total: NonZeroU64::new(past).unwrap(),
        }),
        out_of_range("total", "a whole number from 1 to 9223372036854775807")
    );
    let names = [
        "tick",
        "frame_us_mean",
        "frame_us_max",
        "tick_us_mean",
        "tick_us_max",
        "allocations",
        "allocations_max",
    ];
    for (place, name) in names.iter().enumerate() {
        let mut whole = [0; 7];
        whole[place] = past;
        let [tick, rest @ ..] = whole;
        assert_eq!(
            write(&metrics(tick, [0; 6], rest)),
            out_of_range(name, to_whole),
            "{name}"
        );
    }
}

#[test]
fn an_error_says_where_it_is() {
    let line = r#"{"type":"finding","tick":1,"category":"game","check":"a","level":"info","entity":{"index":1,"generation":0,"save_id":null},"count":1,"message":""}"#;
    assert_eq!(
        read(line).unwrap_err().to_string(),
        "diagnostics error at `entity.generation`: not a whole number from 1 to 4294967295"
    );
    assert_eq!(
        read(&" ".repeat(MAX_LINE_BYTES + 1))
            .unwrap_err()
            .to_string(),
        "diagnostics error in the line: the line is longer than 65536 bytes"
    );
    assert_eq!(
        read_control(r#"{"type":"check","name":"A","on":true}"#)
            .unwrap_err()
            .to_string(),
        "diagnostics error at `name`: not a check's name: 1 to 64 ASCII lowercase letters, \
         digits and `_`, the first a letter"
    );
}
