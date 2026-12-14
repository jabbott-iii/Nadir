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

//! A session: what the studio keeps of a demo's records, from a demo that
//! runs or from a session's file (`nadir_codec::diagnostics`, ADR-0113),
//! and the filters of the Log tab. [`Session::take`] is given each
//! [`Event`] the reader of the lines sends, in order; it does no I/O, so it
//! is tested on events made by hand.
//!
//! A demo's first line names its game and the format's version. A first
//! line that is not that line, or is of a newer version, is not read on:
//! the studio would misread the rest. Any later line that is not a record,
//! or is a second first line, is noted and passed over.

use std::collections::VecDeque;
use std::fmt;
use std::num::NonZeroU64;

use nadir::log::Level;
use nadir_codec::CodecError;
use nadir_codec::diagnostics::{
    self, Category, EntityId, ErrorKind, Finding, Log, Metrics, Record,
};

/// The most log records and findings a session keeps, the last ones: the
/// rest are counted. A busy demo logs a few hundred records a second.
pub(crate) const MAX_ENTRIES: usize = 100_000;
/// The most seconds of metrics a session keeps, the last ones: an hour.
pub(crate) const MAX_SECONDS: usize = 3_600;
/// The most lines passed over that a session keeps, the first ones; the
/// rest are counted.
pub(crate) const MAX_NOTES: usize = 100;

/// What the reader of a demo's standard output, or of a session's file,
/// sends.
#[derive(Debug)]
pub(crate) enum Event {
    /// A line that is a record: its number, from 1, and the record.
    Record { line: u64, record: Record },
    /// A line that is not one: its number, and why.
    Refused { line: u64, why: Refusal },
    /// The session's file can no longer be written, and why: the records
    /// from then on are not saved.
    Unsaved(String),
    /// The lines ended, or could not be read on, and why.
    Ended(Option<String>),
}

/// Why a line is not a record.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// It is longer than `diagnostics::MAX_LINE_BYTES`.
    TooLong,
    /// It is not UTF-8.
    NotUtf8,
    /// `diagnostics::read` refused it.
    Record(CodecError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(
                f,
                "the line is longer than {} bytes",
                diagnostics::MAX_LINE_BYTES
            ),
            Self::NotUtf8 => f.write_str("the line is not UTF-8"),
            Self::Record(error) => write!(f, "{error}"),
        }
    }
}

/// A row of the Log tab: a record of the demo's log, or a finding of one
/// of its checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Log(Log),
    Finding(Finding),
}

impl Entry {
    /// The tick the record was written at.
    pub(crate) fn tick(&self) -> u64 {
        match self {
            Self::Log(log) => log.tick,
            Self::Finding(finding) => finding.tick,
        }
    }

    /// Its level, a finding's severity read as the log's level of the
    /// same name.
    pub(crate) fn level(&self) -> Level {
        match self {
            Self::Log(log) => log.level,
            Self::Finding(finding) => match finding.level {
                diagnostics::Severity::Error => Level::Error,
                diagnostics::Severity::Warn => Level::Warn,
                // `Info`, and a severity of a later format.
                _ => Level::Info,
            },
        }
    }
}

/// What a session's events changed that the caller acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Nothing it acts on.
    None,
    /// The lines cannot be read on: stop the demo, or the file's reader.
    Broken,
}

/// The kinds of entry the Log tab can show: every one, the log's records,
/// or one category's findings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    All,
    Log,
    Findings(Category),
}

impl Kind {
    /// The kinds, in the order the filter lists them.
    pub(crate) const ALL: [Self; 9] = [
        Self::All,
        Self::Log,
        Self::Findings(Category::Runtime),
        Self::Findings(Category::Hierarchy),
        Self::Findings(Category::Assets),
        Self::Findings(Category::Timing),
        Self::Findings(Category::Audio),
        Self::Findings(Category::Paths),
        Self::Findings(Category::Game),
    ];
    /// Their names, as the filter shows them.
    pub(crate) const NAMES: [&'static str; 9] = [
        "all",
        "log",
        "runtime",
        "hierarchy",
        "assets",
        "timing",
        "audio",
        "paths",
        "game",
    ];
}

/// The log's levels, the most severe first, as the filters and the
/// settings list them.
pub(crate) const LEVELS: [Level; 5] = [
    Level::Error,
    Level::Warn,
    Level::Info,
    Level::Debug,
    Level::Trace,
];
/// Their names.
pub(crate) const LEVEL_NAMES: [&str; 5] = ["error", "warn", "info", "debug", "trace"];

/// Which entries the Log tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Filter {
    /// The least severe level shown, an index of [`LEVELS`].
    pub(crate) level: usize,
    /// The kind shown, an index of [`Kind::ALL`].
    pub(crate) kind: usize,
    /// The entity, as typed: see [`EntityQuery::parse`].
    pub(crate) entity: String,
    /// Text that the entry's message, target or check holds, in any case
    /// of its ASCII letters.
    pub(crate) text: String,
}

impl Default for Filter {
    /// Every entry down to `trace`.
    fn default() -> Self {
        Self {
            level: LEVELS.len() - 1,
            kind: 0,
            entity: String::new(),
            text: String::new(),
        }
    }
}

/// An entity the filter shows the findings of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EntityQuery {
    /// No entity typed: every entry.
    Any,
    /// `12`: the entity of that index, of any generation.
    Index(u32),
    /// `12v3`: the entity of that index and generation.
    Exact(u32, u32),
    /// `#7`: the entity of that save id.
    Save(u64),
    /// Text that is none of those: no entry.
    Invalid,
}

impl EntityQuery {
    /// Reads `text`, its spaces at either end left out: empty for
    /// [`EntityQuery::Any`], else `12`, `12v3` or `#7`.
    pub(crate) fn parse(text: &str) -> Self {
        let text = text.trim();
        if text.is_empty() {
            return Self::Any;
        }
        // Digits alone: `parse` takes a `+` too, and refuses an empty
        // string itself.
        fn whole<T: std::str::FromStr>(digits: &str) -> Option<T> {
            let digits_only = digits.bytes().all(|byte| byte.is_ascii_digit());
            digits_only.then(|| digits.parse().ok()).flatten()
        }
        let query = if let Some(save) = text.strip_prefix('#') {
            whole(save).map(Self::Save)
        } else if let Some((index, generation)) = text.split_once('v') {
            whole(index)
                .zip(whole(generation))
                .map(|(index, generation)| Self::Exact(index, generation))
        } else {
            whole(text).map(Self::Index)
        };
        query.unwrap_or(Self::Invalid)
    }

    /// Whether a finding of `entity`, if it names one, is shown.
    fn matches(self, entity: Option<&EntityId>) -> bool {
        match (self, entity) {
            (Self::Any, _) => true,
            (Self::Invalid, _) | (_, None) => false,
            (Self::Index(index), Some(entity)) => entity.index == index,
            (Self::Exact(index, generation), Some(entity)) => {
                entity.index == index && entity.generation.get() == generation
            }
            (Self::Save(save), Some(entity)) => entity.save_id == Some(save),
        }
    }
}

/// The filter, read once for the entries it is matched against.
struct Compiled<'a> {
    level: Level,
    kind: Kind,
    entity: EntityQuery,
    text: &'a str,
}

impl<'a> Compiled<'a> {
    fn of(filter: &'a Filter) -> Self {
        Self {
            level: LEVELS.get(filter.level).copied().unwrap_or(Level::Trace),
            kind: Kind::ALL.get(filter.kind).copied().unwrap_or(Kind::All),
            entity: EntityQuery::parse(&filter.entity),
            text: filter.text.trim(),
        }
    }

    fn matches(&self, entry: &Entry) -> bool {
        if entry.level() > self.level {
            return false;
        }
        match (entry, self.kind) {
            (_, Kind::All) | (Entry::Log(_), Kind::Log) => {}
            (Entry::Finding(finding), Kind::Findings(category)) if finding.category == category => {
            }
            _ => return false,
        }
        let entity = match entry {
            Entry::Log(_) => None,
            Entry::Finding(finding) => finding.entity.as_ref(),
        };
        if !self.entity.matches(entity) {
            return false;
        }
        match entry {
            Entry::Log(log) => holds(&log.message, self.text) || holds(&log.target, self.text),
            Entry::Finding(finding) => {
                holds(&finding.message, self.text) || holds(&finding.check, self.text)
            }
        }
    }
}

/// Whether `haystack` holds `needle`, in any case of its ASCII letters;
/// an empty needle is in every text.
pub(crate) fn holds(haystack: &str, needle: &str) -> bool {
    let (haystack, needle) = (haystack.as_bytes(), needle.as_bytes());
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// What the studio keeps of a session.
#[derive(Debug)]
pub(crate) struct Session {
    /// The game and the engine, as the first line names them.
    pub(crate) game: Option<(String, String)>,
    /// The log's records and the findings, oldest first, at most
    /// [`MAX_ENTRIES`].
    entries: VecDeque<Entry>,
    /// The number of the first of `entries`, counting from 0 at the
    /// session's first entry.
    first: u64,
    /// The metrics of the last [`MAX_SECONDS`] seconds, oldest first.
    pub(crate) metrics: VecDeque<Metrics>,
    /// The records the demo dropped, all told, as it last said.
    pub(crate) dropped: Option<NonZeroU64>,
    /// The first [`MAX_NOTES`] lines passed over, each with why.
    pub(crate) notes: Vec<String>,
    /// How many lines were passed over in all.
    pub(crate) passed_over: u64,
    /// Why the lines cannot be read on, if they cannot.
    pub(crate) broken: Option<String>,
    /// Why the records stopped being saved, if they did.
    pub(crate) unsaved: Option<String>,
    /// Whether the lines ended, and why, if it is known.
    pub(crate) ended: Option<Option<String>>,
    /// The filter the Log tab shows the entries through.
    pub(crate) filter: Filter,
    /// The filter `shown` was made for.
    shown_for: Filter,
    /// The numbers of the entries the filter shows, in order.
    shown: VecDeque<u64>,
}

impl Session {
    /// A session with nothing read yet, shown through `filter`.
    pub(crate) fn new(filter: Filter) -> Self {
        Self {
            game: None,
            entries: VecDeque::new(),
            first: 0,
            metrics: VecDeque::new(),
            dropped: None,
            notes: Vec::new(),
            passed_over: 0,
            broken: None,
            unsaved: None,
            ended: None,
            shown_for: filter.clone(),
            filter,
            shown: VecDeque::new(),
        }
    }

    /// The entries kept, oldest first.
    pub(crate) fn entries(&self) -> impl ExactSizeIterator<Item = &Entry> + '_ {
        self.entries.iter()
    }

    /// How many entries were read and are no longer kept.
    pub(crate) fn forgotten(&self) -> u64 {
        self.first
    }

    /// Takes in the next event.
    pub(crate) fn take(&mut self, event: Event) -> Change {
        if self.broken.is_some() {
            return Change::None;
        }
        match event {
            Event::Record { line, record } => self.record(line, record),
            Event::Refused { line, why } => {
                if line == 1 {
                    let why = match &why {
                        Refusal::Record(CodecError::Diagnostics {
                            kind: ErrorKind::NewerVersion { found },
                            ..
                        }) => format!(
                            "the demo writes version {found} of the diagnostics channel, and this \
                             studio reads version {} at most: use a studio and a demo of one \
                             release",
                            diagnostics::VERSION
                        ),
                        _ => format!("its first line is not the diagnostics channel's: {why}"),
                    };
                    self.broken = Some(why);
                    return Change::Broken;
                }
                self.note(line, &why);
                Change::None
            }
            Event::Unsaved(why) => {
                self.unsaved = Some(why);
                Change::None
            }
            Event::Ended(why) => {
                self.ended = Some(why);
                Change::None
            }
        }
    }

    fn record(&mut self, line: u64, record: Record) -> Change {
        if line == 1 {
            return match record {
                Record::Diagnostics { game, engine, .. } => {
                    self.game = Some((game, engine));
                    Change::None
                }
                _ => {
                    self.broken = Some(
                        "its first line is not the diagnostics channel's first line".to_string(),
                    );
                    Change::Broken
                }
            };
        }
        match record {
            Record::Diagnostics { .. } => self.note(line, &"a second first line"),
            Record::Log(log) => self.push(Entry::Log(log)),
            Record::Finding(finding) => self.push(Entry::Finding(finding)),
            Record::Metrics(metrics) => {
                if self.metrics.len() == MAX_SECONDS {
                    self.metrics.pop_front();
                }
                self.metrics.push_back(metrics);
            }
            Record::Dropped { total } => self.dropped = Some(total),
            // A record of a later version of the format, which a demo of
            // this version does not write.
            _ => self.note(line, &"a record this studio does not know"),
        }
        Change::None
    }

    fn note(&mut self, line: u64, why: &dyn fmt::Display) {
        self.passed_over += 1;
        if self.notes.len() < MAX_NOTES {
            self.notes.push(format!("line {line}: {why}"));
        }
    }

    fn push(&mut self, entry: Entry) {
        if self.entries.len() == MAX_ENTRIES {
            self.entries.pop_front();
            self.first += 1;
            while self
                .shown
                .front()
                .is_some_and(|&number| number < self.first)
            {
                self.shown.pop_front();
            }
        }
        let number = self.first + self.entries.len() as u64;
        if self.filter == self.shown_for && Compiled::of(&self.filter).matches(&entry) {
            self.shown.push_back(number);
        }
        self.entries.push_back(entry);
    }

    /// Makes the list of the entries the filter shows again, if the filter
    /// changed since it was last made.
    pub(crate) fn refresh(&mut self) {
        if self.filter == self.shown_for {
            return;
        }
        let compiled = Compiled::of(&self.filter);
        self.shown.clear();
        for (number, entry) in (self.first..).zip(&self.entries) {
            if compiled.matches(entry) {
                self.shown.push_back(number);
            }
        }
        self.shown_for = self.filter.clone();
    }

    /// How many entries the filter shows, as [`Session::refresh`] last made
    /// the list.
    pub(crate) fn shown_len(&self) -> usize {
        self.shown.len()
    }

    /// The entry at `index` of those the filter shows, oldest first.
    pub(crate) fn shown_at(&self, index: usize) -> Option<&Entry> {
        let number = *self.shown.get(index)?;
        let offset = usize::try_from(number.checked_sub(self.first)?).ok()?;
        self.entries.get(offset)
    }
}

#[cfg(test)]
mod tests;
