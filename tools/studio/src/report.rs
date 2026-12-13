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

//! What the studio knows of a running cook from its report
//! (`nadir_codec::cook_report`, ADR-0109): the cook's version, the last
//! run that ended, and the lines it could not take. [`Report::take`] is
//! given each [`Event`] that the reader of the cook's standard output
//! sends, in order; it does no I/O, so it is tested on events made by
//! hand.
//!
//! A report is one line of its version, then runs: a start, the run's
//! jobs, files not cooked, warnings and at most one failure, then an end.
//! A report whose first line is not its version, or is of a newer version,
//! is not read on: the studio would misread it. Any other line that is
//! not a record, or is a record out of its place, is noted and passed
//! over.

use std::fmt;

use nadir_codec::CodecError;
use nadir_codec::cook_report::{self, ErrorKind, Job, Record, Run, State};

/// The most lines passed over that the report keeps, the first ones; the
/// rest are counted.
pub(crate) const MAX_NOTES: usize = 100;
/// The most jobs, files not cooked and warnings, each, that a run keeps;
/// the rest are counted. The cook's report puts no bound on them, and the
/// studio holds each run until the next ends.
pub(crate) const MAX_ITEMS: usize = 100_000;

/// What the reader of the cook's standard output sends.
#[derive(Debug)]
pub(crate) enum Event {
    /// A line that is a record: its number, from 1, and the record.
    Record { line: u64, record: Record },
    /// A line that is not one: its number, and why.
    Refused { line: u64, why: Refusal },
    /// The output ended, or could not be read on, and why.
    Ended(Option<String>),
}

/// Why a line is not a record.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// It is longer than `cook_report::MAX_LINE_BYTES`.
    TooLong,
    /// It is not UTF-8.
    NotUtf8,
    /// `cook_report::read` refused it.
    Record(CodecError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(
                f,
                "the line is longer than {} bytes",
                cook_report::MAX_LINE_BYTES
            ),
            Self::NotUtf8 => f.write_str("the line is not UTF-8"),
            Self::Record(error) => write!(f, "{error}"),
        }
    }
}

/// Where the cook is, by its report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// It started, and no run has started yet.
    Waiting,
    /// A run is under way.
    Running,
    /// The last run ended, and the cook waits for a change.
    Watching,
    /// The report cannot be read on, and why: the cook is to be stopped.
    Broken(String),
    /// The cook's output ended, and why, if it is known.
    Ended(Option<String>),
}

/// A run's failure: the file it names, if any, and what went wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Failure {
    pub(crate) path: Option<String>,
    pub(crate) message: String,
}

/// A run, as its records gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RunState {
    /// A cook or a check.
    pub(crate) run: Run,
    /// Its jobs, in the report's order.
    pub(crate) jobs: Vec<Job>,
    /// The files it did not cook, and why.
    pub(crate) skipped: Vec<(String, String)>,
    pub(crate) warnings: Vec<String>,
    pub(crate) failure: Option<Failure>,
    /// How many jobs, files not cooked and warnings were left out past
    /// [`MAX_ITEMS`] of each.
    pub(crate) left_out: usize,
    /// Whether it ended without failing.
    pub(crate) ok: bool,
}

impl RunState {
    fn new(run: Run) -> Self {
        Self {
            run,
            jobs: Vec::new(),
            skipped: Vec::new(),
            warnings: Vec::new(),
            failure: None,
            left_out: 0,
            ok: false,
        }
    }

    /// How many of its jobs are in each state, in the order of
    /// `State::ALL`.
    pub(crate) fn counts(&self) -> [usize; 4] {
        let mut counts = [0; 4];
        for job in &self.jobs {
            if let Some(at) = State::ALL.iter().position(|&state| state == job.state)
                && let Some(count) = counts.get_mut(at)
            {
                *count += 1;
            }
        }
        counts
    }
}

/// `item` pushed to `list` if it holds fewer than [`MAX_ITEMS`]; else
/// counted in `left_out`.
fn push<T>(list: &mut Vec<T>, item: T, left_out: &mut usize) {
    if list.len() < MAX_ITEMS {
        list.push(item);
    } else {
        *left_out += 1;
    }
}

/// What an event changed that the caller acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Nothing it acts on.
    None,
    /// A run ended: [`Report::last`] is it.
    RunEnded,
    /// The report cannot be read on: stop the cook.
    Broken,
}

/// What the studio knows from a cook's report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Report {
    /// The cook, as its report's first line names it.
    pub(crate) cook: Option<String>,
    pub(crate) phase: Phase,
    /// The last run that ended.
    pub(crate) last: Option<RunState>,
    /// The run under way.
    current: Option<RunState>,
    /// The first [`MAX_NOTES`] lines passed over, each with why.
    pub(crate) notes: Vec<String>,
    /// How many lines were passed over in all.
    pub(crate) passed_over: u64,
}

impl Report {
    /// A report of a cook that has just started.
    pub(crate) fn new() -> Self {
        Self {
            cook: None,
            phase: Phase::Waiting,
            last: None,
            current: None,
            notes: Vec::new(),
            passed_over: 0,
        }
    }

    /// Takes in the next event.
    pub(crate) fn take(&mut self, event: Event) -> Change {
        if matches!(self.phase, Phase::Broken(_) | Phase::Ended(_)) {
            return Change::None;
        }
        match event {
            Event::Ended(why) => {
                self.current = None;
                self.phase = Phase::Ended(why);
                Change::None
            }
            Event::Refused { line, why } if self.cook.is_none() => {
                let message = match why {
                    Refusal::Record(CodecError::CookReport {
                        kind: ErrorKind::NewerVersion { found },
                        ..
                    }) => format!(
                        "the cook's report is of version {found}, newer than {}, the newest this \
                         studio reads: use a studio and a cook of one release",
                        cook_report::VERSION
                    ),
                    why => format!("line {line} of the cook's output is not its report's: {why}"),
                };
                self.phase = Phase::Broken(message);
                Change::Broken
            }
            Event::Refused { line, why } => {
                self.note(line, &why);
                Change::None
            }
            Event::Record { line, record } => self.record(line, record),
        }
    }

    /// Takes in a record.
    fn record(&mut self, line: u64, record: Record) -> Change {
        if self.cook.is_none() {
            return match record {
                Record::Report { cook, .. } => {
                    self.cook = Some(cook);
                    Change::None
                }
                _ => {
                    self.phase = Phase::Broken(format!(
                        "line {line} of the cook's output is not its report's version line"
                    ));
                    Change::Broken
                }
            };
        }
        match record {
            Record::Report { .. } => self.note(line, &"a second version line"),
            Record::Start { run } => {
                if self.current.is_some() {
                    self.note(line, &"a run started before the last one ended");
                }
                self.current = Some(RunState::new(run));
                self.phase = Phase::Running;
            }
            Record::End { ok } => match self.current.take() {
                Some(mut run) => {
                    run.ok = ok;
                    self.last = Some(run);
                    self.phase = Phase::Watching;
                    return Change::RunEnded;
                }
                None => self.note(line, &"a run ended that had not started"),
            },
            record => {
                let problem = match &mut self.current {
                    None => Some("a record outside a run"),
                    Some(run) => match record {
                        Record::Job(job) => {
                            push(&mut run.jobs, job, &mut run.left_out);
                            None
                        }
                        Record::Skipped { path, reason } => {
                            push(&mut run.skipped, (path, reason), &mut run.left_out);
                            None
                        }
                        Record::Warning { message } => {
                            push(&mut run.warnings, message, &mut run.left_out);
                            None
                        }
                        Record::Failed { .. } if run.failure.is_some() => {
                            Some("a second failure in one run")
                        }
                        Record::Failed { path, message } => {
                            run.failure = Some(Failure { path, message });
                            None
                        }
                        // A record of a later format, which this studio
                        // does not know of.
                        _ => Some("a record this studio does not know"),
                    },
                };
                if let Some(problem) = problem {
                    self.note(line, &problem);
                }
            }
        }
        Change::None
    }

    /// Notes that line `line` was passed over, and why.
    fn note(&mut self, line: u64, why: &dyn fmt::Display) {
        self.passed_over += 1;
        if self.notes.len() < MAX_NOTES {
            self.notes.push(format!("line {line}: {why}"));
        }
    }

    /// The cook's output ended with `why`, as the studio learned when it
    /// stopped it: unless the report already says why it is not read on.
    pub(crate) fn ended(&mut self, why: String) {
        if !matches!(self.phase, Phase::Broken(_)) {
            self.current = None;
            self.phase = Phase::Ended(Some(why));
        }
    }
}

#[cfg(test)]
mod tests {
    use nadir_codec::cook_report::{Input, Kind, Role};

    use super::*;

    fn record(line: u64, record: Record) -> Event {
        Event::Record { line, record }
    }

    fn header() -> Record {
        Record::Report {
            version: 1,
            cook: "nadir-cook 0.5.0".to_string(),
        }
    }

    fn job(name: &str, state: State) -> Job {
        Job {
            name: name.to_string(),
            kind: Kind::Data,
            state,
            inputs: vec![Input {
                path: format!("{name}.jsonc"),
                role: Role::Data,
            }],
        }
    }

    /// A report fed `records`, a line each from line 1.
    fn fed(records: Vec<Record>) -> (Report, Vec<Change>) {
        let mut report = Report::new();
        let changes = records
            .into_iter()
            .zip(1..)
            .map(|(each, line)| report.take(record(line, each)))
            .collect();
        (report, changes)
    }

    #[test]
    fn a_run_is_kept_once_it_ends() {
        let (report, changes) = fed(vec![
            header(),
            Record::Start { run: Run::Cook },
            Record::Job(job("data/a", State::Cooked)),
            Record::Job(job("data/b", State::Fresh)),
            Record::Skipped {
                path: "notes.txt".to_string(),
                reason: "no pipeline cooks it".to_string(),
            },
            Record::Warning {
                message: "careful".to_string(),
            },
        ]);
        assert_eq!(report.cook.as_deref(), Some("nadir-cook 0.5.0"));
        assert_eq!(report.phase, Phase::Running);
        assert_eq!(report.last, None);
        assert!(changes.iter().all(|&change| change == Change::None));
        let mut report = report;
        assert_eq!(
            report.take(record(7, Record::End { ok: true })),
            Change::RunEnded
        );
        assert_eq!(report.phase, Phase::Watching);
        let last = report.last.clone().expect("a run");
        assert_eq!(
            last,
            RunState {
                run: Run::Cook,
                jobs: vec![job("data/a", State::Cooked), job("data/b", State::Fresh)],
                skipped: vec![("notes.txt".to_string(), "no pipeline cooks it".to_string())],
                warnings: vec!["careful".to_string()],
                failure: None,
                left_out: 0,
                ok: true,
            }
        );
        assert_eq!(last.counts(), [1, 1, 0, 0]);
        assert_eq!(report.passed_over, 0);
    }

    #[test]
    fn a_failed_run_keeps_its_failure_and_the_check_s_jobs() {
        let (report, changes) = fed(vec![
            header(),
            Record::Start { run: Run::Cook },
            Record::Failed {
                path: Some("data/a.jsonc".to_string()),
                message: "bad".to_string(),
            },
            Record::Job(job("data/a", State::Failed)),
            Record::Job(job("data/b", State::Stale)),
            Record::End { ok: false },
        ]);
        assert_eq!(changes.last(), Some(&Change::RunEnded));
        let last = report.last.expect("a run");
        assert!(!last.ok);
        assert_eq!(
            last.failure,
            Some(Failure {
                path: Some("data/a.jsonc".to_string()),
                message: "bad".to_string(),
            })
        );
        assert_eq!(last.counts(), [0, 0, 1, 1]);
    }

    #[test]
    fn the_next_run_replaces_the_last_once_it_ends() {
        let (mut report, _) = fed(vec![
            header(),
            Record::Start { run: Run::Cook },
            Record::Job(job("data/a", State::Cooked)),
            Record::End { ok: true },
            Record::Start { run: Run::Check },
        ]);
        // The run under way does not replace the last until it ends.
        assert_eq!(report.last.as_ref().map(|run| run.run), Some(Run::Cook));
        assert_eq!(report.phase, Phase::Running);
        report.take(record(6, Record::End { ok: true }));
        let last = report.last.expect("a run");
        assert_eq!((last.run, last.jobs.len()), (Run::Check, 0));
    }

    #[test]
    fn a_report_that_does_not_start_with_its_version_is_not_read_on() {
        let (report, changes) = fed(vec![Record::Start { run: Run::Cook }, header()]);
        assert_eq!(changes, vec![Change::Broken, Change::None]);
        assert_eq!(
            report.phase,
            Phase::Broken(
                "line 1 of the cook's output is not its report's version line".to_string()
            )
        );
        assert_eq!(report.cook, None);
    }

    #[test]
    fn a_newer_report_is_not_read_on() {
        let mut report = Report::new();
        let refused = cook_report::read(
            r#"{"type":"report","version":2,"cook":"nadir-cook 9.0.0"}"#,
            nadir_codec::Limits::default(),
        )
        .expect_err("a newer version");
        let change = report.take(Event::Refused {
            line: 1,
            why: Refusal::Record(refused),
        });
        assert_eq!(change, Change::Broken);
        assert_eq!(
            report.phase,
            Phase::Broken(
                "the cook's report is of version 2, newer than 1, the newest this studio reads: \
                 use a studio and a cook of one release"
                    .to_string()
            )
        );
        // Nothing after it is read.
        assert_eq!(report.take(record(2, header())), Change::None);
        assert_eq!(report.cook, None);
    }

    #[test]
    fn a_first_line_that_is_not_a_record_is_not_read_on() {
        let mut report = Report::new();
        report.take(Event::Refused {
            line: 1,
            why: Refusal::NotUtf8,
        });
        assert_eq!(
            report.phase,
            Phase::Broken(
                "line 1 of the cook's output is not its report's: the line is not UTF-8"
                    .to_string()
            )
        );
    }

    #[test]
    fn lines_out_of_place_are_noted_and_passed_over() {
        let (mut report, _) = fed(vec![
            header(),
            Record::Job(job("data/a", State::Cooked)),
            Record::End { ok: true },
            header(),
            Record::Start { run: Run::Cook },
            Record::Failed {
                path: None,
                message: "first".to_string(),
            },
            Record::Failed {
                path: None,
                message: "second".to_string(),
            },
            Record::Start { run: Run::Cook },
        ]);
        report.take(Event::Refused {
            line: 9,
            why: Refusal::TooLong,
        });
        assert_eq!(
            report.notes,
            vec![
                "line 2: a record outside a run".to_string(),
                "line 3: a run ended that had not started".to_string(),
                "line 4: a second version line".to_string(),
                "line 7: a second failure in one run".to_string(),
                "line 8: a run started before the last one ended".to_string(),
                format!(
                    "line 9: the line is longer than {} bytes",
                    cook_report::MAX_LINE_BYTES
                ),
            ]
        );
        assert_eq!(report.passed_over, 6);
        // The run cut off by line 8 is not kept: only the one it started.
        report.take(record(10, Record::End { ok: true }));
        assert_eq!(report.last.expect("a run").failure, None);
    }

    #[test]
    fn notes_past_the_limit_are_counted_not_kept() {
        let mut report = Report::new();
        report.take(record(1, header()));
        for line in 0..MAX_NOTES as u64 + 5 {
            report.take(Event::Refused {
                line: line + 2,
                why: Refusal::NotUtf8,
            });
        }
        assert_eq!(report.notes.len(), MAX_NOTES);
        assert_eq!(report.passed_over, MAX_NOTES as u64 + 5);
    }

    #[test]
    fn a_run_keeps_at_most_its_limit_of_each_list() {
        let mut report = Report::new();
        report.take(record(1, header()));
        report.take(record(2, Record::Start { run: Run::Cook }));
        for line in 0..MAX_ITEMS as u64 + 2 {
            report.take(record(
                line + 3,
                Record::Warning {
                    message: String::new(),
                },
            ));
        }
        report.take(record(0, Record::Job(job("data/a", State::Fresh))));
        report.take(record(0, Record::End { ok: true }));
        let last = report.last.expect("a run");
        assert_eq!(last.warnings.len(), MAX_ITEMS);
        assert_eq!(last.jobs.len(), 1);
        assert_eq!(last.left_out, 2);
    }

    #[test]
    fn the_end_of_the_output_ends_the_report() {
        let (mut report, _) = fed(vec![header(), Record::Start { run: Run::Cook }]);
        report.take(Event::Ended(None));
        assert_eq!(report.phase, Phase::Ended(None));
        // A run cut off is not kept, and nothing after the end is read.
        report.take(record(3, Record::End { ok: true }));
        assert_eq!(report.last, None);
        report.ended("exit status: 1".to_string());
        assert_eq!(
            report.phase,
            Phase::Ended(Some("exit status: 1".to_string()))
        );
        // A broken report keeps saying why it is broken.
        let (mut broken, _) = fed(vec![Record::End { ok: true }]);
        broken.ended("exit status: 1".to_string());
        assert!(matches!(broken.phase, Phase::Broken(_)));
    }
}
