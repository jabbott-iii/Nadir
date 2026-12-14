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

//! The diagnostics channel: what a game built with the facade's
//! `diagnostics` feature writes on its standard output while the studio
//! runs it as a demo, and what the studio writes on the game's standard
//! input to say what it wants (`docs/subsystems/assets-and-codecs.md`,
//! "The diagnostics channel"; ADR-0113). Each [`Record`] the game writes,
//! and each [`Control`] the studio writes, is one line of JSON, which
//! [`write()`] and [`write_control`] make, and [`read`] and
//! [`read_control`] check and read back.
//!
//! ```text
//! {"type":"diagnostics","version":1,"game":"Sandbox","engine":"nadir 0.5.0"}
//! {"type":"log","tick":0,"level":"info","target":"nadir::app","message":"the window is open"}
//! {"type":"finding","tick":312,"category":"hierarchy","check":"parent_loop","level":"error","entity":{"index":7,"generation":1,"save_id":null},"count":2,"message":"its parents loop"}
//! {"type":"metrics","tick":360,"frames":60,"ticks":60,"frame_us_mean":16650,"frame_us_max":17012,"tick_us_mean":412,"tick_us_max":980,"entities":214,"draw_calls":9,"sprites":180,"voices":3,"allocations":0,"allocations_max":0}
//! {"type":"dropped","total":12}
//! ```
//!
//! ```text
//! {"type":"studio","version":1,"studio":"nadir-studio 0.5.0"}
//! {"type":"category","name":"timing","on":true,"level":"warn"}
//! {"type":"check","name":"frame_hitch","on":false}
//! {"type":"log","target":null,"level":"debug"}
//! {"type":"log","target":"nadir_render","level":null}
//! ```
//!
//! # The game's records
//!
//! The game's first line is one [`Record::Diagnostics`], which gives the
//! version. Then come its log's records, the faults its checks find, its
//! metrics once a second, and how many records it dropped when the studio
//! read too slowly, in the order they happen.
//!
//! | `type` | Members | Record |
//! | :- | :- | :- |
//! | `diagnostics` | `version`, a whole number from 1 to [`VERSION`]; `game` and `engine`, labels | [`Record::Diagnostics`] |
//! | `log` | `tick`; `level`, a log level's name; `target`, a module path; `message` | [`Record::Log`] |
//! | `finding` | `tick`; `category`; `check`, a name; `level`, a severity's name; `entity`, `null` or an object of `index`, `generation` and `save_id` (`null` or a whole number); `count`; `message` | [`Record::Finding`] |
//! | `metrics` | `tick`; `frames`; `ticks`; `frame_us_mean`; `frame_us_max`; `tick_us_mean`; `tick_us_max`; `entities`; `draw_calls`; `sprites`; `voices`; `allocations`; `allocations_max` | [`Record::Metrics`] |
//! | `dropped` | `total` | [`Record::Dropped`] |
//!
//! # The studio's records
//!
//! The studio's first line is one [`Control::Studio`], which gives the
//! version. Then each line changes one setting of the game's.
//!
//! | `type` | Members | Record |
//! | :- | :- | :- |
//! | `studio` | `version`, as above; `studio`, a label | [`Control::Studio`] |
//! | `category` | `name`, a category's name; `on`, `true` or `false`; `level`, a severity's name | [`Control::Category`] |
//! | `check` | `name`, a name; `on`, `true` or `false` | [`Control::Check`] |
//! | `log` | `target`, `null` or a module path; `level`, a log level's name, or `null` with a target | [`Control::LogLevel`], [`Control::TargetLevel`] |
//!
//! # Values
//!
//! - **Names:** a category is one of [`Category::ALL`], a severity one of
//!   [`Severity::ALL`], each by its `name`. A log level is named as the
//!   settings file names it ([`settings::level_name`]), and a log target
//!   is a module path the settings file takes ([`settings::is_module_path`]).
//!   A check's name is one [`is_name`] takes.
//! - **Whole numbers:** `count`, `generation` from 1, and `frames`,
//!   `ticks`, `entities`, `draw_calls`, `sprites`, `voices` and `index`
//!   from 0, each up to `u32::MAX`; `total` from 1, and `tick`, the
//!   microseconds (`_us_`), `allocations`, `allocations_max` and `save_id`
//!   from 0, each up to [`MAX_WHOLE`], the largest whole number the JSON
//!   reader keeps.
//! - **Text:** a label (`game`, `engine`, `studio`) of at most
//!   [`MAX_LABEL_BYTES`], and a `message` of at most [`MAX_MESSAGE_BYTES`].
//!   The JSON writer escapes no character into more than six bytes, so
//!   every record whose texts are within these fits a line of
//!   [`MAX_LINE_BYTES`].
//!
//! # Reading
//!
//! Each side reads lines from another process, so [`read`] and
//! [`read_control`] check each line as untrusted input:
//!
//! - a line of at most [`MAX_LINE_BYTES`], ending in `\n` or `\r\n` or not
//!   at all, read as JSON within `limits` (nadir-codec's reader, which
//!   takes JSONC's comments and trailing commas too, and members in any
//!   order);
//! - one object, whose `type` names a record, with each member the record
//!   has and no other, each of its type and within its range or limit.
//!
//! A version newer than [`VERSION`] is [`ErrorKind::NewerVersion`]: the
//! format changes only with its version, so a reader stops there rather
//! than misread what follows. What order the records come in is the
//! reader's to check: these functions read one line each.
//!
//! [`settings::level_name`]: crate::settings::level_name
//! [`settings::is_module_path`]: crate::settings::is_module_path

use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};

use nadir_core::log::Level;

use crate::json::{self, Value};
use crate::reading::quoted;
use crate::settings::{is_module_path, level_from_name, level_name};
use crate::{CodecError, Limits};

/// The version of the format that [`write()`] and [`write_control`]
/// write, and the newest that [`read`] and [`read_control`] take.
pub const VERSION: u32 = 1;

/// The most bytes a line may have, its line break left out: 64 KiB, which
/// holds any record whose texts are within their limits.
pub const MAX_LINE_BYTES: usize = 64 * 1024;

/// The most bytes of a `message`: 8 KiB. [`write()`] refuses a longer
/// one, so a writer whose messages may be longer cuts them to fit first.
pub const MAX_MESSAGE_BYTES: usize = 8 * 1024;

/// The most bytes of a label: a game's title (`game`), the engine's
/// version (`engine`) and the studio's (`studio`).
pub const MAX_LABEL_BYTES: usize = 256;

/// The most bytes of a check's name ([`is_name`]).
pub const MAX_NAME_BYTES: usize = 64;

/// The largest value of a member that a `u64` holds, such as `tick`:
/// 2^63 − 1, the largest whole number the JSON reader keeps.
pub const MAX_WHOLE: u64 = i64::MAX.unsigned_abs();

/// One line the game writes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Record {
    /// The game's first line.
    Diagnostics {
        /// The format's version: [`VERSION`] when the game writes it.
        version: u32,
        /// The game's title.
        game: String,
        /// The engine the game is built with, such as `nadir 0.5.0`.
        engine: String,
    },
    /// A record of the game's log.
    Log(Log),
    /// The faults one check found in a second.
    Finding(Finding),
    /// The metrics of a second.
    Metrics(Metrics),
    /// How many records the game has dropped since it started, because
    /// the studio did not read them in time.
    Dropped {
        /// The records dropped, all told.
        total: NonZeroU64,
    },
}

/// A record of the game's log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Log {
    /// The ticks the game had run when the record was written.
    pub tick: u64,
    /// How severe it is.
    pub level: Level,
    /// The module that logged it, such as `nadir_render::batch`.
    pub target: String,
    /// What it says.
    pub message: String,
}

/// The faults one check found in a second: the first, and how many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    /// The ticks the game had run when the first was found.
    pub tick: u64,
    /// The check's category.
    pub category: Category,
    /// The check's name, such as `parent_loop`.
    pub check: String,
    /// How severe the check says its faults are.
    pub level: Severity,
    /// The entity of the first fault, if it is one entity's.
    pub entity: Option<EntityId>,
    /// How many faults the check found in the second, the first included.
    pub count: NonZeroU32,
    /// What the first fault is.
    pub message: String,
}

/// An entity of the game, as a finding names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityId {
    /// Its slot in the game's world, which a later entity may reuse.
    pub index: u32,
    /// Its generation, which tells it from the slot's other entities.
    pub generation: NonZeroU32,
    /// Its id in saves (a `SaveId`), if it has one: the same from one run
    /// to the next, and, for a level's entity, made from its id in the
    /// LDtk project. At most [`MAX_WHOLE`].
    pub save_id: Option<u64>,
}

/// The metrics of a second of the game.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct Metrics {
    /// The ticks the game had run at the end of the second.
    pub tick: u64,
    /// The frames of the second.
    pub frames: u32,
    /// The ticks of the second.
    pub ticks: u32,
    /// How long a frame of the second took, on average, in microseconds.
    pub frame_us_mean: u64,
    /// How long the longest frame of the second took, in microseconds.
    pub frame_us_max: u64,
    /// How long a tick of the second took, on average, in microseconds.
    pub tick_us_mean: u64,
    /// How long the longest tick of the second took, in microseconds.
    pub tick_us_max: u64,
    /// The entities alive at the end of the second.
    pub entities: u32,
    /// The draw calls of the second's last frame.
    pub draw_calls: u32,
    /// The sprites the second's last frame drew.
    pub sprites: u32,
    /// The voices sounding at the end of the second.
    pub voices: u32,
    /// The heap allocations of the second's frames.
    pub allocations: u64,
    /// The heap allocations of the second's frame that made the most.
    pub allocations_max: u64,
}

/// What kind of fault a check looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Category {
    /// A value the simulation should never hold: a position that is not a
    /// number, an entity outside its level.
    Runtime,
    /// A broken chain of parents: a dead parent, or a loop.
    Hierarchy,
    /// An asset that did not load, or that something drawn lacks.
    Assets,
    /// A tick or a frame that took too long.
    Timing,
    /// The sound: an underrun, a voice stolen.
    Audio,
    /// A path that the pathfinder did not find.
    Paths,
    /// A check the game adds of its own.
    Game,
}

impl Category {
    /// Every category, in the order of its variants.
    pub const ALL: [Self; 7] = [
        Self::Runtime,
        Self::Hierarchy,
        Self::Assets,
        Self::Timing,
        Self::Audio,
        Self::Paths,
        Self::Game,
    ];

    /// Its name in the channel.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Runtime => "runtime",
            Self::Hierarchy => "hierarchy",
            Self::Assets => "assets",
            Self::Timing => "timing",
            Self::Audio => "audio",
            Self::Paths => "paths",
            Self::Game => "game",
        }
    }
}

/// How severe a check's faults are. Lower is more severe, as with log
/// levels: `Error < Info`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Severity {
    /// The game is wrong: what it shows or does is not what it should.
    Error,
    /// Something is likely wrong, or costs more than it should.
    Warn,
    /// Worth knowing, but not wrong.
    Info,
}

impl Severity {
    /// Every severity, most severe first.
    pub const ALL: [Self; 3] = [Self::Error, Self::Warn, Self::Info];

    /// Its name in the channel.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warn => "warn",
            Self::Info => "info",
        }
    }
}

/// One line the studio writes, to change a setting of the game's.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Control {
    /// The studio's first line.
    Studio {
        /// The format's version: [`VERSION`] when the studio writes it.
        version: u32,
        /// The studio that writes it, such as `nadir-studio 0.5.0`.
        studio: String,
    },
    /// Turns a category's checks on or off, and sets the least severe of
    /// their findings that the game sends.
    Category {
        /// The category.
        category: Category,
        /// Whether its checks run.
        on: bool,
        /// The least severe finding sent: [`Severity::Warn`] sends
        /// errors and warnings.
        level: Severity,
    },
    /// Turns one check on or off, by its name.
    Check {
        /// The check's name.
        name: String,
        /// Whether it runs, while its category's checks run.
        on: bool,
    },
    /// Sets the log's level for every target without one of its own:
    /// `{"type":"log","target":null,"level":…}`.
    LogLevel(Level),
    /// Sets one target's log level, or with `None` drops it, so that the
    /// target logs at the level of the targets around it:
    /// `{"type":"log","target":…,"level":…}`.
    TargetLevel {
        /// The target, a module path.
        target: String,
        /// Its level, if it has one of its own.
        level: Option<Level>,
    },
}

/// Why [`read`] or [`read_control`] refused a line, or [`write()`] or
/// [`write_control`] a record. See [`CodecError::Diagnostics`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The line is longer than [`MAX_LINE_BYTES`].
    TooLong {
        /// The limit.
        limit: usize,
    },
    /// The line is not an object.
    NotAnObject,
    /// A member the record needs is missing.
    Missing,
    /// A member that the record does not have.
    Unknown,
    /// A member of the wrong type.
    WrongType {
        /// What it should be, such as "a string".
        expected: &'static str,
    },
    /// A `type` that names no record.
    UnknownRecord,
    /// A category, severity or log level that is not one of its names.
    UnknownName,
    /// A version newer than [`VERSION`].
    NewerVersion {
        /// The version found.
        found: i64,
    },
    /// A version below 1.
    BadVersion,
    /// A whole number outside its range.
    OutOfRange {
        /// The range, such as "a whole number from 1 to 4294967295".
        expected: &'static str,
    },
    /// A check's name that [`is_name`] refuses.
    BadName,
    /// A log target that is not a module path
    /// ([`settings::is_module_path`](crate::settings::is_module_path)).
    BadTarget,
    /// A text longer than its limit.
    TextTooLong {
        /// The limit, in bytes.
        limit: usize,
    },
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { limit } => write!(f, "the line is longer than {limit} bytes"),
            Self::NotAnObject => f.write_str("not an object"),
            Self::Missing => f.write_str("missing"),
            Self::Unknown => f.write_str("not a member of this record"),
            Self::WrongType { expected } | Self::OutOfRange { expected } => {
                write!(f, "not {expected}")
            }
            Self::UnknownRecord => f.write_str("not the type of a record"),
            Self::UnknownName => f.write_str("not one of the names it takes"),
            Self::NewerVersion { found } => write!(
                f,
                "version {found} is newer than {VERSION}, the newest this reader takes"
            ),
            Self::BadVersion => f.write_str("not a version: versions start at 1"),
            Self::BadName => write!(
                f,
                "not a check's name: 1 to {MAX_NAME_BYTES} ASCII lowercase letters, digits and \
                 `_`, the first a letter"
            ),
            Self::BadTarget => f.write_str(
                "not a module path: parts of ASCII letters, digits and `_`, joined by `::`",
            ),
            Self::TextTooLong { limit } => write!(f, "longer than {limit} bytes"),
        }
    }
}

/// Whether `text` is a check's name: 1 to [`MAX_NAME_BYTES`] bytes of
/// ASCII lowercase letters, digits and `_`, the first a letter, as in
/// `parent_loop`. A game's checks are named so too.
///
/// ```
/// use nadir_codec::diagnostics::is_name;
///
/// assert!(is_name("parent_loop"));
/// assert!(is_name("ammo2"));
/// assert!(!is_name(""));
/// assert!(!is_name("2ammo"));
/// assert!(!is_name("_ammo"));
/// assert!(!is_name("Parent_loop"));
/// assert!(!is_name("parent loop"));
/// assert!(!is_name("game.ammo"));
/// ```
pub fn is_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    text.len() <= MAX_NAME_BYTES
        && bytes.next().is_some_and(|first| first.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// "A whole number", for [`ErrorKind::WrongType`].
const A_WHOLE_NUMBER: &str = "a whole number";
/// The ranges of [`ErrorKind::OutOfRange`].
const FROM_0_TO_U32: &str = "a whole number from 0 to 4294967295";
const FROM_1_TO_U32: &str = "a whole number from 1 to 4294967295";
const FROM_0_TO_WHOLE: &str = "a whole number from 0 to 9223372036854775807";
const FROM_1_TO_WHOLE: &str = "a whole number from 1 to 9223372036854775807";

/// `record` as a line the game writes, ending in `\n`. Its members are in
/// the order of the table in the [module docs](self), `type` first, as
/// compact JSON, so the same record always gives the same line.
///
/// # Errors
///
/// [`CodecError::Diagnostics`] for what [`read`] would refuse, so that
/// every line written reads back as its record:
/// [`ErrorKind::BadVersion`] for a version of 0 or newer than [`VERSION`];
/// [`ErrorKind::TextTooLong`] for a label or a message over its limit;
/// [`ErrorKind::BadName`] for a check's name that [`is_name`] refuses;
/// [`ErrorKind::BadTarget`] for a log target that is not a module path;
/// and [`ErrorKind::OutOfRange`] for a number above [`MAX_WHOLE`].
pub fn write(record: &Record) -> Result<String, CodecError> {
    let members = match record {
        Record::Diagnostics {
            version,
            game,
            engine,
        } => vec![
            ("type", text("diagnostics")),
            ("version", version_value(*version)?),
            ("game", label_value("game", game)?),
            ("engine", label_value("engine", engine)?),
        ],
        Record::Log(log) => vec![
            ("type", text("log")),
            ("tick", whole_value("tick", log.tick, FROM_0_TO_WHOLE)?),
            ("level", text(level_name(log.level))),
            ("target", target_value("target", &log.target)?),
            ("message", message_value("message", &log.message)?),
        ],
        Record::Finding(finding) => vec![
            ("type", text("finding")),
            ("tick", whole_value("tick", finding.tick, FROM_0_TO_WHOLE)?),
            ("category", text(finding.category.name())),
            ("check", name_value("check", &finding.check)?),
            ("level", text(finding.level.name())),
            ("entity", entity_value(finding.entity)?),
            ("count", Value::Int(i64::from(finding.count.get()))),
            ("message", message_value("message", &finding.message)?),
        ],
        Record::Metrics(metrics) => metrics_members(metrics)?,
        Record::Dropped { total } => vec![
            ("type", text("dropped")),
            ("total", whole_value("total", total.get(), FROM_1_TO_WHOLE)?),
        ],
    };
    Ok(line(members))
}

/// `control` as a line the studio writes, ending in `\n`, as [`write()`]
/// writes the game's.
///
/// # Errors
///
/// [`CodecError::Diagnostics`] for what [`read_control`] would refuse:
/// [`ErrorKind::BadVersion`] for a version of 0 or newer than [`VERSION`];
/// [`ErrorKind::TextTooLong`] for a label over its limit;
/// [`ErrorKind::BadName`] for a check's name that [`is_name`] refuses; and
/// [`ErrorKind::BadTarget`] for a log target that is not a module path.
pub fn write_control(control: &Control) -> Result<String, CodecError> {
    let members = match control {
        Control::Studio { version, studio } => vec![
            ("type", text("studio")),
            ("version", version_value(*version)?),
            ("studio", label_value("studio", studio)?),
        ],
        Control::Category {
            category,
            on,
            level,
        } => vec![
            ("type", text("category")),
            ("name", text(category.name())),
            ("on", Value::Bool(*on)),
            ("level", text(level.name())),
        ],
        Control::Check { name, on } => vec![
            ("type", text("check")),
            ("name", name_value("name", name)?),
            ("on", Value::Bool(*on)),
        ],
        Control::LogLevel(level) => vec![
            ("type", text("log")),
            ("target", Value::Null),
            ("level", text(level_name(*level))),
        ],
        Control::TargetLevel { target, level } => vec![
            ("type", text("log")),
            ("target", target_value("target", target)?),
            (
                "level",
                level.map_or(Value::Null, |level| text(level_name(level))),
            ),
        ],
    };
    Ok(line(members))
}

/// Reads `line`, one line the game wrote, as its record, checking it as
/// the [module docs](self) say.
///
/// # Errors
///
/// - [`CodecError::Diagnostics`] with [`ErrorKind::TooLong`] for a line
///   longer than [`MAX_LINE_BYTES`], before it is parsed;
/// - [`CodecError::Json`] if the line is not JSON, or breaks `limits`;
/// - [`CodecError::Diagnostics`] if it is not a record, saying where: `at`
///   is the member, such as `entity.generation`, or empty for the line.
pub fn read(line: &str, limits: Limits) -> Result<Record, CodecError> {
    let value = parse(line, limits)?;
    let mut object = Members::of(&value, "")?;
    let record = match object.text("type")? {
        "diagnostics" => Record::Diagnostics {
            version: object.version()?,
            game: object.label("game")?,
            engine: object.label("engine")?,
        },
        "log" => Record::Log(Log {
            tick: object.whole("tick")?,
            level: object.log_level("level")?,
            target: object.target("target")?,
            message: object.message("message")?,
        }),
        "finding" => Record::Finding(Finding {
            tick: object.whole("tick")?,
            category: object.choice("category", &Category::ALL, Category::name)?,
            check: object.name("check")?,
            level: object.choice("level", &Severity::ALL, Severity::name)?,
            entity: entity(object.take("entity")?)?,
            count: object.count("count")?,
            message: object.message("message")?,
        }),
        "metrics" => Record::Metrics(metrics(&mut object)?),
        "dropped" => Record::Dropped {
            total: object.total("total")?,
        },
        _ => return Err(error("type", ErrorKind::UnknownRecord)),
    };
    object.finish()?;
    Ok(record)
}

/// Reads `line`, one line the studio wrote, as its record, checking it as
/// [`read`] checks the game's.
///
/// # Errors
///
/// As [`read`]'s. A `log` record whose `target` and `level` are both
/// `null` is [`ErrorKind::WrongType`] at `level`.
pub fn read_control(line: &str, limits: Limits) -> Result<Control, CodecError> {
    let value = parse(line, limits)?;
    let mut object = Members::of(&value, "")?;
    let control = match object.text("type")? {
        "studio" => Control::Studio {
            version: object.version()?,
            studio: object.label("studio")?,
        },
        "category" => Control::Category {
            category: object.choice("name", &Category::ALL, Category::name)?,
            on: object.boolean("on")?,
            level: object.choice("level", &Severity::ALL, Severity::name)?,
        },
        "check" => Control::Check {
            name: object.name("name")?,
            on: object.boolean("on")?,
        },
        "log" => {
            let target = if object.take("target")?.is_null() {
                None
            } else {
                Some(object.target("target")?)
            };
            let level = if object.take("level")?.is_null() {
                None
            } else {
                Some(object.log_level("level")?)
            };
            match (target, level) {
                (None, Some(level)) => Control::LogLevel(level),
                (Some(target), level) => Control::TargetLevel { target, level },
                (None, None) => {
                    return Err(error(
                        "level",
                        ErrorKind::WrongType {
                            expected: "a level's name, as `target` is `null`",
                        },
                    ));
                }
            }
        }
        _ => return Err(error("type", ErrorKind::UnknownRecord)),
    };
    object.finish()?;
    Ok(control)
}

/// `line` as JSON, its line break left out, after checking its length.
fn parse(line: &str, limits: Limits) -> Result<Value, CodecError> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() > MAX_LINE_BYTES {
        return Err(error(
            "",
            ErrorKind::TooLong {
                limit: MAX_LINE_BYTES,
            },
        ));
    }
    json::parse(line, limits)
}

/// The members of a record as its line: compact JSON and a `\n`.
fn line(members: Vec<(&str, Value)>) -> String {
    let object = Value::Object(
        members
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    );
    let mut line = json::to_string_compact(&object);
    line.push('\n');
    line
}

/// A string's value.
fn text(text: &str) -> Value {
    Value::String(text.to_string())
}

/// A version's value, if it is one the reader takes.
fn version_value(version: u32) -> Result<Value, CodecError> {
    if (1..=VERSION).contains(&version) {
        Ok(Value::Int(i64::from(version)))
    } else {
        Err(error("version", ErrorKind::BadVersion))
    }
}

/// A label's value at `at`, if it is within [`MAX_LABEL_BYTES`].
fn label_value(at: &str, label: &str) -> Result<Value, CodecError> {
    within(at, label, MAX_LABEL_BYTES).map(text)
}

/// A message's value at `at`, if it is within [`MAX_MESSAGE_BYTES`].
fn message_value(at: &str, message: &str) -> Result<Value, CodecError> {
    within(at, message, MAX_MESSAGE_BYTES).map(text)
}

/// A check's name's value at `at`, if [`is_name`] takes it.
fn name_value(at: &str, name: &str) -> Result<Value, CodecError> {
    if is_name(name) {
        Ok(text(name))
    } else {
        Err(error(at, ErrorKind::BadName))
    }
}

/// A log target's value at `at`, if it is a module path.
fn target_value(at: &str, target: &str) -> Result<Value, CodecError> {
    if is_module_path(target) {
        Ok(text(target))
    } else {
        Err(error(at, ErrorKind::BadTarget))
    }
}

/// A whole number's value at `at`, if it is at most [`MAX_WHOLE`];
/// `expected` names its range.
fn whole_value(at: &str, value: u64, expected: &'static str) -> Result<Value, CodecError> {
    i64::try_from(value)
        .map(Value::Int)
        .map_err(|_| range(at, expected))
}

/// A finding's `entity`.
fn entity_value(entity: Option<EntityId>) -> Result<Value, CodecError> {
    let Some(entity) = entity else {
        return Ok(Value::Null);
    };
    let save_id = match entity.save_id {
        Some(id) => whole_value("entity.save_id", id, FROM_0_TO_WHOLE)?,
        None => Value::Null,
    };
    Ok(Value::Object(vec![
        ("index".to_string(), Value::Int(i64::from(entity.index))),
        (
            "generation".to_string(),
            Value::Int(i64::from(entity.generation.get())),
        ),
        ("save_id".to_string(), save_id),
    ]))
}

/// The members of a `metrics` record.
fn metrics_members(metrics: &Metrics) -> Result<Vec<(&'static str, Value)>, CodecError> {
    let small = |value: u32| Value::Int(i64::from(value));
    let whole = |at: &str, value: u64| whole_value(at, value, FROM_0_TO_WHOLE);
    Ok(vec![
        ("type", text("metrics")),
        ("tick", whole("tick", metrics.tick)?),
        ("frames", small(metrics.frames)),
        ("ticks", small(metrics.ticks)),
        (
            "frame_us_mean",
            whole("frame_us_mean", metrics.frame_us_mean)?,
        ),
        ("frame_us_max", whole("frame_us_max", metrics.frame_us_max)?),
        ("tick_us_mean", whole("tick_us_mean", metrics.tick_us_mean)?),
        ("tick_us_max", whole("tick_us_max", metrics.tick_us_max)?),
        ("entities", small(metrics.entities)),
        ("draw_calls", small(metrics.draw_calls)),
        ("sprites", small(metrics.sprites)),
        ("voices", small(metrics.voices)),
        ("allocations", whole("allocations", metrics.allocations)?),
        (
            "allocations_max",
            whole("allocations_max", metrics.allocations_max)?,
        ),
    ])
}

/// `text` at `at`, if it has at most `limit` bytes.
fn within<'t>(at: &str, text: &'t str, limit: usize) -> Result<&'t str, CodecError> {
    if text.len() <= limit {
        Ok(text)
    } else {
        Err(error(at, ErrorKind::TextTooLong { limit }))
    }
}

/// A finding's `entity`: `null`, or an object of `index`, `generation`
/// and `save_id`.
fn entity(value: &Value) -> Result<Option<EntityId>, CodecError> {
    if value.is_null() {
        return Ok(None);
    }
    if value.as_object().is_none() {
        return Err(error(
            "entity",
            ErrorKind::WrongType {
                expected: "`null` or an object",
            },
        ));
    }
    let mut object = Members::of(value, "entity")?;
    let index = object.small("index")?;
    let generation = object.count("generation")?;
    let save_id = if object.take("save_id")?.is_null() {
        None
    } else {
        Some(object.whole("save_id")?)
    };
    object.finish()?;
    Ok(Some(EntityId {
        index,
        generation,
        save_id,
    }))
}

/// A `metrics` record's members.
fn metrics(object: &mut Members<'_>) -> Result<Metrics, CodecError> {
    let mut metrics = Metrics {
        tick: object.whole("tick")?,
        ..Metrics::default()
    };
    metrics.frames = object.small("frames")?;
    metrics.ticks = object.small("ticks")?;
    metrics.frame_us_mean = object.whole("frame_us_mean")?;
    metrics.frame_us_max = object.whole("frame_us_max")?;
    metrics.tick_us_mean = object.whole("tick_us_mean")?;
    metrics.tick_us_max = object.whole("tick_us_max")?;
    metrics.entities = object.small("entities")?;
    metrics.draw_calls = object.small("draw_calls")?;
    metrics.sprites = object.small("sprites")?;
    metrics.voices = object.small("voices")?;
    metrics.allocations = object.whole("allocations")?;
    metrics.allocations_max = object.whole("allocations_max")?;
    Ok(metrics)
}

/// A [`CodecError::Diagnostics`] at `at`.
fn error(at: &str, kind: ErrorKind) -> CodecError {
    CodecError::Diagnostics {
        at: at.to_string(),
        kind,
    }
}

/// An [`ErrorKind::OutOfRange`] at `at`.
fn range(at: &str, expected: &'static str) -> CodecError {
    error(at, ErrorKind::OutOfRange { expected })
}

/// An object's members, each taken at most once, so that what is left is
/// what the record does not have.
struct Members<'v> {
    /// Where the object is: empty for the line, or `entity`.
    at: &'v str,
    members: &'v [(String, Value)],
    /// Whether each member was taken, by its place.
    taken: Vec<bool>,
}

impl<'v> Members<'v> {
    /// The members of `value`, an object at `at`.
    fn of(value: &'v Value, at: &'v str) -> Result<Self, CodecError> {
        let members = value
            .as_object()
            .ok_or_else(|| error(at, ErrorKind::NotAnObject))?;
        Ok(Self {
            at,
            members,
            taken: vec![false; members.len()],
        })
    }

    /// Where the member `name` is.
    fn at(&self, name: &str) -> String {
        if self.at.is_empty() {
            name.to_string()
        } else {
            format!("{}.{name}", self.at)
        }
    }

    /// The member `name`, which the record needs.
    fn take(&mut self, name: &str) -> Result<&'v Value, CodecError> {
        let members = self.members;
        let (place, (_, value)) = members
            .iter()
            .enumerate()
            .find(|(_, (key, _))| key == name)
            .ok_or_else(|| error(&self.at(name), ErrorKind::Missing))?;
        if let Some(taken) = self.taken.get_mut(place) {
            *taken = true;
        }
        Ok(value)
    }

    /// The member `name`, a string.
    fn text(&mut self, name: &str) -> Result<&'v str, CodecError> {
        let value = self.take(name)?;
        value.as_str().ok_or_else(|| {
            error(
                &self.at(name),
                ErrorKind::WrongType {
                    expected: "a string",
                },
            )
        })
    }

    /// The member `name`, a label.
    fn label(&mut self, name: &str) -> Result<String, CodecError> {
        let text = self.text(name)?;
        Ok(within(&self.at(name), text, MAX_LABEL_BYTES)?.to_string())
    }

    /// The member `name`, a message.
    fn message(&mut self, name: &str) -> Result<String, CodecError> {
        let text = self.text(name)?;
        Ok(within(&self.at(name), text, MAX_MESSAGE_BYTES)?.to_string())
    }

    /// The member `name`, a check's name.
    fn name(&mut self, name: &str) -> Result<String, CodecError> {
        let text = self.text(name)?;
        if is_name(text) {
            Ok(text.to_string())
        } else {
            Err(error(&self.at(name), ErrorKind::BadName))
        }
    }

    /// The member `name`, a log target.
    fn target(&mut self, name: &str) -> Result<String, CodecError> {
        let text = self.text(name)?;
        if is_module_path(text) {
            Ok(text.to_string())
        } else {
            Err(error(&self.at(name), ErrorKind::BadTarget))
        }
    }

    /// The member `name`, a string that is the name of one of `all`.
    fn choice<T: Copy>(
        &mut self,
        name: &str,
        all: &[T],
        name_of: impl Fn(T) -> &'static str,
    ) -> Result<T, CodecError> {
        let text = self.text(name)?;
        all.iter()
            .copied()
            .find(|&each| name_of(each) == text)
            .ok_or_else(|| error(&self.at(name), ErrorKind::UnknownName))
    }

    /// The member `name`, a log level's name.
    fn log_level(&mut self, name: &str) -> Result<Level, CodecError> {
        let text = self.text(name)?;
        level_from_name(text).ok_or_else(|| error(&self.at(name), ErrorKind::UnknownName))
    }

    /// The member `name`, `true` or `false`.
    fn boolean(&mut self, name: &str) -> Result<bool, CodecError> {
        let value = self.take(name)?;
        value.as_bool().ok_or_else(|| {
            error(
                &self.at(name),
                ErrorKind::WrongType {
                    expected: "`true` or `false`",
                },
            )
        })
    }

    /// The member `name`, a number written as a whole one: at most
    /// [`MAX_WHOLE`], as the JSON reader keeps no larger.
    fn number(&mut self, name: &str) -> Result<i64, CodecError> {
        let value = self.take(name)?;
        value.as_i64().ok_or_else(|| {
            error(
                &self.at(name),
                ErrorKind::WrongType {
                    expected: A_WHOLE_NUMBER,
                },
            )
        })
    }

    /// The member `name`, a whole number from 0 to [`MAX_WHOLE`].
    fn whole(&mut self, name: &str) -> Result<u64, CodecError> {
        let number = self.number(name)?;
        u64::try_from(number).map_err(|_| range(&self.at(name), FROM_0_TO_WHOLE))
    }

    /// The member `name`, a whole number from 1 to [`MAX_WHOLE`].
    fn total(&mut self, name: &str) -> Result<NonZeroU64, CodecError> {
        let number = self.number(name)?;
        u64::try_from(number)
            .ok()
            .and_then(NonZeroU64::new)
            .ok_or_else(|| range(&self.at(name), FROM_1_TO_WHOLE))
    }

    /// The member `name`, a whole number from 0 to `u32::MAX`.
    fn small(&mut self, name: &str) -> Result<u32, CodecError> {
        let number = self.number(name)?;
        u32::try_from(number).map_err(|_| range(&self.at(name), FROM_0_TO_U32))
    }

    /// The member `name`, a whole number from 1 to `u32::MAX`.
    fn count(&mut self, name: &str) -> Result<NonZeroU32, CodecError> {
        let number = self.number(name)?;
        u32::try_from(number)
            .ok()
            .and_then(NonZeroU32::new)
            .ok_or_else(|| range(&self.at(name), FROM_1_TO_U32))
    }

    /// The member `version`: from 1 to [`VERSION`].
    fn version(&mut self) -> Result<u32, CodecError> {
        let found = self.take("version")?;
        let version = found.as_i64().ok_or_else(|| {
            error(
                "version",
                ErrorKind::WrongType {
                    expected: A_WHOLE_NUMBER,
                },
            )
        })?;
        match u32::try_from(version) {
            Ok(known) if (1..=VERSION).contains(&known) => Ok(known),
            _ if version < 1 => Err(error("version", ErrorKind::BadVersion)),
            _ => Err(error("version", ErrorKind::NewerVersion { found: version })),
        }
    }

    /// Refuses the first member not taken, which the record does not
    /// have, quoting its name.
    fn finish(self) -> Result<(), CodecError> {
        match self
            .members
            .iter()
            .zip(&self.taken)
            .find(|(_, taken)| !**taken)
        {
            Some(((name, _), _)) => Err(error(&self.at(&quoted(name)), ErrorKind::Unknown)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_is_its_own() {
        let categories: Vec<&str> = Category::ALL.iter().map(|each| each.name()).collect();
        assert_eq!(
            categories,
            [
                "runtime",
                "hierarchy",
                "assets",
                "timing",
                "audio",
                "paths",
                "game"
            ]
        );
        let severities: Vec<&str> = Severity::ALL.iter().map(|each| each.name()).collect();
        assert_eq!(severities, ["error", "warn", "info"]);
    }

    #[test]
    fn severities_order_as_log_levels_do() {
        assert!(Severity::Error < Severity::Warn && Severity::Warn < Severity::Info);
        assert!(Level::Error < Level::Warn && Level::Warn < Level::Info);
    }

    #[test]
    fn the_largest_whole_number_is_the_largest_json_integer() {
        assert_eq!(MAX_WHOLE, 9_223_372_036_854_775_807);
        assert_eq!(i64::try_from(MAX_WHOLE), Ok(i64::MAX));
        assert!(FROM_0_TO_WHOLE.ends_with(&MAX_WHOLE.to_string()));
        assert!(FROM_1_TO_U32.ends_with(&u32::MAX.to_string()));
    }

    #[test]
    fn a_name_is_at_most_its_limit() {
        let longest = format!("a{}", "b".repeat(MAX_NAME_BYTES - 1));
        assert!(is_name(&longest));
        assert!(!is_name(&format!("{longest}c")));
    }

    #[test]
    fn a_member_s_place_is_named_inside_its_object() {
        let value = json::parse(r#"{"a": 1}"#, Limits::default()).expect("JSON");
        assert_eq!(Members::of(&value, "").expect("an object").at("a"), "a");
        assert_eq!(
            Members::of(&value, "entity")
                .expect("an object")
                .at("index"),
            "entity.index"
        );
    }
}
