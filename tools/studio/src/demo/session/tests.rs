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

//! The session as it takes events made by hand: its first line, the
//! records it keeps and forgets, the lines it passes over, and the Log
//! tab's filters.

use std::num::{NonZeroU32, NonZeroU64};

use nadir_codec::diagnostics::Severity;

use super::*;

fn first() -> Event {
    Event::Record {
        line: 1,
        record: Record::Diagnostics {
            version: diagnostics::VERSION,
            game: "Cave".to_string(),
            engine: "nadir 0.5.0".to_string(),
        },
    }
}

fn log(tick: u64, level: Level, target: &str, message: &str) -> Log {
    Log {
        tick,
        level,
        target: target.to_string(),
        message: message.to_string(),
    }
}

fn finding(tick: u64, category: Category, entity: Option<EntityId>, message: &str) -> Finding {
    Finding {
        tick,
        category,
        check: format!("{}_check", category.name()),
        level: Severity::Warn,
        entity,
        count: NonZeroU32::MIN,
        message: message.to_string(),
    }
}

fn entity(index: u32, generation: u32, save_id: Option<u64>) -> EntityId {
    EntityId {
        index,
        generation: NonZeroU32::new(generation).expect("a generation above 0"),
        save_id,
    }
}

/// A session that took its first line, then `records` on the lines after.
fn session(records: Vec<Record>) -> Session {
    let mut session = Session::new(Filter::default());
    assert_eq!(session.take(first()), Change::None);
    for (line, record) in (2..).zip(records) {
        assert_eq!(session.take(Event::Record { line, record }), Change::None);
    }
    session
}

/// The entries `session`'s filter shows, oldest first.
fn shown(session: &mut Session) -> Vec<Entry> {
    session.refresh();
    (0..session.shown_len())
        .map(|index| session.shown_at(index).expect("shown").clone())
        .collect()
}

#[test]
fn the_first_line_names_the_game_and_the_records_after_it_are_kept() {
    let hello = log(1, Level::Info, "game", "hello");
    let found = finding(2, Category::Runtime, None, "a NaN");
    let mut metrics = Metrics::default();
    metrics.tick = 60;
    let total = NonZeroU64::new(7).expect("7");
    let session = session(vec![
        Record::Log(hello.clone()),
        Record::Finding(found.clone()),
        Record::Metrics(metrics),
        Record::Dropped { total },
    ]);
    assert_eq!(
        session.game,
        Some(("Cave".to_string(), "nadir 0.5.0".to_string()))
    );
    let entries: Vec<&Entry> = session.entries().collect();
    assert_eq!(entries, [&Entry::Log(hello), &Entry::Finding(found)]);
    assert_eq!(session.metrics, [metrics]);
    assert_eq!(session.dropped, Some(total));
    assert_eq!(session.passed_over, 0);
    assert_eq!(session.broken, None);
}

#[test]
fn a_first_line_of_a_newer_version_breaks_the_session_and_says_so() {
    let mut session = Session::new(Filter::default());
    let why = Refusal::Record(CodecError::Diagnostics {
        at: "version".to_string(),
        kind: ErrorKind::NewerVersion { found: 2 },
    });
    assert_eq!(
        session.take(Event::Refused { line: 1, why }),
        Change::Broken
    );
    assert_eq!(
        session.broken.as_deref(),
        Some(
            "the demo writes version 2 of the diagnostics channel, and this studio reads version \
             1 at most: use a studio and a demo of one release"
        )
    );
    // Nothing is taken after.
    let record = Record::Log(log(1, Level::Info, "game", "late"));
    assert_eq!(
        session.take(Event::Record { line: 2, record }),
        Change::None
    );
    assert_eq!(session.entries().len(), 0);
}

#[test]
fn a_first_line_that_is_not_the_channel_s_breaks_the_session() {
    let mut session = Session::new(Filter::default());
    assert_eq!(
        session.take(Event::Refused {
            line: 1,
            why: Refusal::NotUtf8
        }),
        Change::Broken
    );
    assert_eq!(
        session.broken.as_deref(),
        Some("its first line is not the diagnostics channel's: the line is not UTF-8")
    );

    let mut session = Session::new(Filter::default());
    let record = Record::Log(log(1, Level::Info, "game", "first"));
    assert_eq!(
        session.take(Event::Record { line: 1, record }),
        Change::Broken
    );
    assert_eq!(
        session.broken.as_deref(),
        Some("its first line is not the diagnostics channel's first line")
    );
    assert_eq!(session.game, None);
}

#[test]
fn later_lines_that_are_not_records_are_noted_and_passed_over() {
    let mut session = session(Vec::new());
    assert_eq!(
        session.take(Event::Refused {
            line: 2,
            why: Refusal::TooLong
        }),
        Change::None
    );
    // A second first line is a record, passed over.
    let second = Event::Record {
        line: 3,
        record: Record::Diagnostics {
            version: 1,
            game: "Other".to_string(),
            engine: "nadir".to_string(),
        },
    };
    assert_eq!(session.take(second), Change::None);
    assert_eq!(
        session.notes,
        [
            "line 2: the line is longer than 65536 bytes",
            "line 3: a second first line"
        ]
    );
    assert_eq!(session.passed_over, 2);
    assert_eq!(
        session.game,
        Some(("Cave".to_string(), "nadir 0.5.0".to_string()))
    );
}

#[test]
fn notes_past_the_most_are_counted_not_kept() {
    let mut session = session(Vec::new());
    let most = MAX_NOTES as u64;
    for line in 2..most + 7 {
        session.take(Event::Refused {
            line,
            why: Refusal::NotUtf8,
        });
    }
    assert_eq!(session.notes.len(), MAX_NOTES);
    assert_eq!(session.passed_over, most + 5);
    assert_eq!(session.notes[0], "line 2: the line is not UTF-8");
}

#[test]
fn the_end_and_an_unsaved_file_are_kept() {
    let mut session = session(Vec::new());
    assert_eq!(session.ended, None);
    session.take(Event::Unsaved("the disk is full".to_string()));
    session.take(Event::Ended(Some("a pipe broke".to_string())));
    assert_eq!(session.unsaved.as_deref(), Some("the disk is full"));
    assert_eq!(session.ended, Some(Some("a pipe broke".to_string())));
    let mut clean = self::session(Vec::new());
    clean.take(Event::Ended(None));
    assert_eq!(clean.ended, Some(None));
}

#[test]
fn entries_past_the_most_forget_the_oldest_and_leave_the_list_shown() {
    let records = (0..MAX_ENTRIES as u64 + 3)
        .map(|tick| {
            let level = if tick % 2 == 0 {
                Level::Info
            } else {
                Level::Debug
            };
            Record::Log(log(tick, level, "game", "tick"))
        })
        .collect();
    let mut session = session(records);
    assert_eq!(session.entries().len(), MAX_ENTRIES);
    assert_eq!(session.forgotten(), 3);
    assert_eq!(session.entries().next().map(Entry::tick), Some(3));
    // The default filter shows every one kept.
    session.refresh();
    assert_eq!(session.shown_len(), MAX_ENTRIES);
    assert_eq!(session.shown_at(0).map(Entry::tick), Some(3));
    assert_eq!(
        session.shown_at(MAX_ENTRIES - 1).map(Entry::tick),
        Some(MAX_ENTRIES as u64 + 2)
    );
    assert_eq!(session.shown_at(MAX_ENTRIES), None);
    // Info and up: the even ticks.
    session.filter.level = 2;
    session.refresh();
    assert_eq!(session.shown_len(), MAX_ENTRIES / 2);
    assert_eq!(session.shown_at(0).map(Entry::tick), Some(4));
    // One more forgets tick 3, which the filter does not show, and adds
    // one it does.
    let tick = MAX_ENTRIES as u64 + 3;
    let record = Record::Log(log(tick, Level::Info, "game", "tick"));
    session.take(Event::Record {
        line: tick + 2,
        record,
    });
    assert_eq!(session.forgotten(), 4);
    assert_eq!(session.shown_len(), MAX_ENTRIES / 2 + 1);
    assert_eq!(session.shown_at(0).map(Entry::tick), Some(4));
    // One more again forgets tick 4, which it shows.
    let record = Record::Log(log(tick + 1, Level::Debug, "game", "tick"));
    session.take(Event::Record {
        line: tick + 3,
        record,
    });
    assert_eq!(session.shown_len(), MAX_ENTRIES / 2);
    assert_eq!(session.shown_at(0).map(Entry::tick), Some(6));
}

#[test]
fn metrics_past_an_hour_forget_the_oldest() {
    let records = (0..MAX_SECONDS as u64 + 2)
        .map(|tick| {
            let mut metrics = Metrics::default();
            metrics.tick = tick;
            Record::Metrics(metrics)
        })
        .collect();
    let session = session(records);
    assert_eq!(session.metrics.len(), MAX_SECONDS);
    assert_eq!(session.metrics.front().map(|metrics| metrics.tick), Some(2));
}

/// A session of a log record of each level, and findings of two
/// categories and entities.
fn mixed() -> Session {
    session(vec![
        Record::Log(log(1, Level::Error, "nadir_engine::app", "Broken pipe")),
        Record::Log(log(2, Level::Warn, "game", "slow")),
        Record::Log(log(3, Level::Info, "game", "level loaded")),
        Record::Log(log(4, Level::Debug, "game::ai", "thinking")),
        Record::Log(log(5, Level::Trace, "game::ai", "path")),
        Record::Finding(finding(
            6,
            Category::Runtime,
            Some(entity(12, 3, None)),
            "a NaN position",
        )),
        Record::Finding(finding(
            7,
            Category::Hierarchy,
            Some(entity(12, 4, Some(7))),
            "a child of none",
        )),
        Record::Finding(finding(8, Category::Runtime, None, "no camera")),
    ])
}

fn ticks(session: &mut Session) -> Vec<u64> {
    shown(session).iter().map(Entry::tick).collect()
}

#[test]
fn the_level_filter_shows_that_level_and_the_more_severe() {
    let mut session = mixed();
    assert_eq!(ticks(&mut session), [1, 2, 3, 4, 5, 6, 7, 8]);
    session.filter.level = 0;
    assert_eq!(ticks(&mut session), [1]);
    // Findings of `warn` show from `warn` on.
    session.filter.level = 1;
    assert_eq!(ticks(&mut session), [1, 2, 6, 7, 8]);
    session.filter.level = 3;
    assert_eq!(ticks(&mut session), [1, 2, 3, 4, 6, 7, 8]);
}

#[test]
fn the_kind_filter_shows_the_log_or_a_category_s_findings() {
    let mut session = mixed();
    session.filter.kind = 1;
    assert_eq!(ticks(&mut session), [1, 2, 3, 4, 5]);
    session.filter.kind = 2;
    assert_eq!(Kind::ALL[2], Kind::Findings(Category::Runtime));
    assert_eq!(ticks(&mut session), [6, 8]);
    session.filter.kind = 3;
    assert_eq!(ticks(&mut session), [7]);
    session.filter.kind = 8;
    assert_eq!(ticks(&mut session), Vec::<u64>::new());
    assert_eq!(Kind::NAMES.len(), Kind::ALL.len());
}

#[test]
fn the_entity_filter_shows_the_findings_of_that_entity() {
    let mut session = mixed();
    session.filter.entity = "12".to_string();
    assert_eq!(ticks(&mut session), [6, 7]);
    session.filter.entity = " 12v4 ".to_string();
    assert_eq!(ticks(&mut session), [7]);
    session.filter.entity = "#7".to_string();
    assert_eq!(ticks(&mut session), [7]);
    session.filter.entity = "13".to_string();
    assert_eq!(ticks(&mut session), Vec::<u64>::new());
    session.filter.entity = "twelve".to_string();
    assert_eq!(ticks(&mut session), Vec::<u64>::new());
    session.filter.entity = String::new();
    assert_eq!(ticks(&mut session).len(), 8);
}

#[test]
fn the_text_filter_matches_the_message_target_or_check_in_any_case() {
    let mut session = mixed();
    session.filter.text = "broken PIPE".to_string();
    assert_eq!(ticks(&mut session), [1]);
    session.filter.text = "GAME::AI".to_string();
    assert_eq!(ticks(&mut session), [4, 5]);
    session.filter.text = "hierarchy_check".to_string();
    assert_eq!(ticks(&mut session), [7]);
    session.filter.text = "  ".to_string();
    assert_eq!(ticks(&mut session).len(), 8);
}

#[test]
fn the_filters_combine() {
    let mut session = mixed();
    session.filter = Filter {
        level: 1,
        kind: 2,
        entity: "12".to_string(),
        text: "nan".to_string(),
    };
    assert_eq!(ticks(&mut session), [6]);
}

#[test]
fn a_record_taken_while_the_filter_changed_shows_after_the_refresh() {
    let mut session = mixed();
    session.refresh();
    session.filter.kind = 1;
    session.take(Event::Record {
        line: 10,
        record: Record::Log(log(9, Level::Info, "game", "late")),
    });
    session.take(Event::Record {
        line: 11,
        record: Record::Finding(finding(10, Category::Runtime, None, "late")),
    });
    assert_eq!(ticks(&mut session), [1, 2, 3, 4, 5, 9]);
    // Taken after the refresh, under the filter shown.
    session.take(Event::Record {
        line: 12,
        record: Record::Log(log(11, Level::Info, "game", "later")),
    });
    session.take(Event::Record {
        line: 13,
        record: Record::Finding(finding(12, Category::Runtime, None, "later")),
    });
    assert_eq!(session.shown_len(), 7);
    assert_eq!(ticks(&mut session), [1, 2, 3, 4, 5, 9, 11]);
}

#[test]
fn an_entity_is_read_as_an_index_a_generation_or_a_save_id() {
    assert_eq!(EntityQuery::parse(""), EntityQuery::Any);
    assert_eq!(EntityQuery::parse("  "), EntityQuery::Any);
    assert_eq!(EntityQuery::parse("0"), EntityQuery::Index(0));
    assert_eq!(
        EntityQuery::parse("4294967295"),
        EntityQuery::Index(u32::MAX)
    );
    assert_eq!(EntityQuery::parse("4294967296"), EntityQuery::Invalid);
    assert_eq!(EntityQuery::parse("12v3"), EntityQuery::Exact(12, 3));
    assert_eq!(EntityQuery::parse("#7"), EntityQuery::Save(7));
    assert_eq!(
        EntityQuery::parse("#18446744073709551615"),
        EntityQuery::Save(u64::MAX)
    );
    for invalid in [
        "+12", "-1", "12v", "v3", "12v+3", "#", "#+7", "1 2", "12V3", "x",
    ] {
        assert_eq!(
            EntityQuery::parse(invalid),
            EntityQuery::Invalid,
            "{invalid}"
        );
    }
}

#[test]
fn holds_ignores_the_case_of_ascii_letters_only() {
    assert!(holds("Broken Pipe", "broken pipe"));
    assert!(holds("anything", ""));
    assert!(!holds("", "a"));
    assert!(!holds("pip", "pipe"));
    assert!(holds("ÉTÉ", "ÉTÉ"));
    assert!(!holds("ÉTÉ", "été"));
}

#[test]
fn an_entry_s_level_is_its_log_level_or_its_finding_s_severity() {
    let mut error = finding(1, Category::Game, None, "x");
    error.level = Severity::Error;
    assert_eq!(Entry::Finding(error).level(), Level::Error);
    let mut info = finding(1, Category::Game, None, "x");
    info.level = Severity::Info;
    assert_eq!(Entry::Finding(info).level(), Level::Info);
    assert_eq!(
        Entry::Log(log(4, Level::Trace, "t", "m")).level(),
        Level::Trace
    );
    assert_eq!(Entry::Log(log(4, Level::Trace, "t", "m")).tick(), 4);
}
