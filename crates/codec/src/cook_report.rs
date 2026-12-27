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

//! The cook's report: what `nadir-cook --report` writes in place of its
//! lines for people, and what the studio reads to show each cook job's
//! state (`docs/subsystems/assets-and-codecs.md`, "The cook's report";
//! ADR-0109). Each [`Record`] is one line of JSON, which [`write()`] makes
//! and [`read`] checks and reads back.
//!
//! ```text
//! {"type":"report","version":1,"cook":"nadir-cook 0.5.0"}
//! {"type":"start","run":"cook"}
//! {"type":"job","name":"atlas/sprites","kind":"atlas","state":"cooked","inputs":[{"path":"sprites/Gem.png","role":"image"}]}
//! {"type":"skipped","path":"notes.txt","reason":"no pipeline cooks it"}
//! {"type":"warning","message":"`sprites/atlas.jsonc` is in a folder with no image"}
//! {"type":"end","ok":true}
//! ```
//!
//! # The records
//!
//! A report starts with one [`Record::Report`], which gives its version.
//! Then each run, a cook or a check, is a [`Record::Start`], its jobs,
//! the files it did not cook, its warnings, at most one failure, and a
//! [`Record::End`]. A watching cook writes a run for each change, under
//! the one report line.
//!
//! | `type` | Members | Record |
//! | :- | :- | :- |
//! | `report` | `version`, a whole number from 1 to [`VERSION`]; `cook`, a string | [`Record::Report`] |
//! | `start` | `run`: `cook` or `check` | [`Record::Start`] |
//! | `job` | `name` and `inputs`, each a path; `kind`, `state`, and `inputs`, an array of objects of `path` and `role` | [`Record::Job`] |
//! | `skipped` | `path`, a path; `reason`, a string | [`Record::Skipped`] |
//! | `warning` | `message`, a string | [`Record::Warning`] |
//! | `failed` | `path`, a path or `null`; `message`, a string | [`Record::Failed`] |
//! | `end` | `ok`, `true` or `false` | [`Record::End`] |
//!
//! The names `kind`, `state` and `role` take are those of [`Kind`],
//! [`State`] and [`Role`] (each type's `name`). A path is below the cook's
//! source folder, as the cook found it, with `/` between its parts
//! ([`is_path`]); a job's name has the same form, such as `atlas/sprites`.
//!
//! # Reading
//!
//! The report comes from another process, so [`read`] checks each line as
//! untrusted input:
//!
//! - a line of at most [`MAX_LINE_BYTES`], ending in `\n` or `\r\n` or not
//!   at all, read as JSON within `limits` (nadir-codec's reader, which
//!   takes JSONC's comments and trailing commas too);
//! - one object, whose `type` names a record, with each member the record
//!   has and no other, each of the right type;
//! - a version from 1 to [`VERSION`], and each path one that [`is_path`]
//!   takes, so that one joined to a folder stays below it.
//!
//! A version newer than [`VERSION`] is [`ErrorKind::NewerVersion`]: the
//! format changes only with its version, so a reader stops there rather
//! than misread what follows.

use std::fmt;

use crate::json::{self, Value};
use crate::reading::{list_for, quoted};
use crate::{CodecError, Limits};

/// The version of the format that [`write()`] writes, and the newest that
/// [`read`] takes.
pub const VERSION: u32 = 1;

/// The most bytes a line may have, its line break left out: 16 MiB, which
/// holds a job of more than 100,000 files.
pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// One line of the report.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Record {
    /// The report's first line.
    Report {
        /// The format's version: [`VERSION`] when the cook writes it.
        version: u32,
        /// The cook that writes the report, such as `nadir-cook 0.5.0`.
        cook: String,
    },
    /// A run starts.
    Start {
        /// What kind of run.
        run: Run,
    },
    /// A job, as the run leaves it.
    Job(Job),
    /// A file the run does not cook, and why.
    Skipped {
        /// The file.
        path: String,
        /// Why it is not cooked.
        reason: String,
    },
    /// What the run says the user should know.
    Warning {
        /// What it says.
        message: String,
    },
    /// The run failed, and stops.
    Failed {
        /// The file it failed on, when the failure names one below the
        /// source folder.
        path: Option<String>,
        /// What went wrong, as the cook says it.
        message: String,
    },
    /// A run ends.
    End {
        /// Whether it ended without failing.
        ok: bool,
    },
}

/// What kind of run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Run {
    /// A cook, which cooks the jobs that are not up to date.
    Cook,
    /// A check, which writes nothing and says which jobs are stale.
    Check,
}

impl Run {
    /// Every run, in the order of its variants.
    pub const ALL: [Self; 2] = [Self::Cook, Self::Check];

    /// Its name in the report.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Cook => "cook",
            Self::Check => "check",
        }
    }
}

/// A job of a run: what the cook makes from a set of source files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// Its name: `atlas/<group>`, `audio/<path>`, `data/<path>` or
    /// `ldtk/<path>`, each path without its extension.
    pub name: String,
    /// What it makes.
    pub kind: Kind,
    /// How the run leaves it.
    pub state: State,
    /// The source files it reads, in the order of their paths, lowercased.
    pub inputs: Vec<Input>,
}

/// What a job makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// An atlas group's pages, atlas file and fonts.
    Atlas,
    /// A sound file, or music.
    Sound,
    /// A data file, a prefab among them.
    Data,
    /// An LDtk project's level files.
    Levels,
}

impl Kind {
    /// Every kind, in the order of its variants.
    pub const ALL: [Self; 4] = [Self::Atlas, Self::Sound, Self::Data, Self::Levels];

    /// Its name in the report.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Atlas => "atlas",
            Self::Sound => "sound",
            Self::Data => "data",
            Self::Levels => "levels",
        }
    }
}

/// How a run leaves a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum State {
    /// Up to date: its outputs are what its source files make, and were
    /// left as they were.
    Fresh,
    /// Cooked by this run.
    Cooked,
    /// Not up to date, and not cooked: a check found it so, or a cook
    /// failed before it was.
    Stale,
    /// The job that reads the file a cook failed on.
    Failed,
}

impl State {
    /// Every state, in the order of its variants.
    pub const ALL: [Self; 4] = [Self::Fresh, Self::Cooked, Self::Stale, Self::Failed];

    /// Its name in the report.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Cooked => "cooked",
            Self::Stale => "stale",
            Self::Failed => "failed",
        }
    }
}

/// A source file of a job.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The file, below the source folder, as the cook found it.
    pub path: String,
    /// What the job reads it as.
    pub role: Role,
}

/// What a job reads a source file as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// A PNG made into a sprite, or a tile set's sprite.
    Image,
    /// The PNG of an Aseprite export's frames.
    Sheet,
    /// An Aseprite export's JSON.
    Export,
    /// A BMFont font.
    Font,
    /// The PNG of a font's glyphs.
    Page,
    /// A file of settings for the file of its name: an image's or an
    /// export's `.sprite.jsonc`, a sound's `.sound.jsonc`, a table's
    /// `.schema.jsonc`. For a table, so are the tables it refers to, and
    /// their schemas, whose ids it is checked against.
    Sidecar,
    /// A folder's `atlas.jsonc`, which names the group it joins.
    Group,
    /// A WAV made into a sound.
    Sound,
    /// A WAV below `audio/music/`, made into music.
    Music,
    /// A data file.
    Data,
    /// A prefab's file, below `data/prefabs/`.
    Prefab,
    /// An LDtk project.
    Project,
    /// An LDtk level file, beside its project.
    Level,
    /// A tile set's PNG, which an LDtk project's levels draw.
    Tileset,
}

impl Role {
    /// Every role, in the order of its variants.
    pub const ALL: [Self; 14] = [
        Self::Image,
        Self::Sheet,
        Self::Export,
        Self::Font,
        Self::Page,
        Self::Sidecar,
        Self::Group,
        Self::Sound,
        Self::Music,
        Self::Data,
        Self::Prefab,
        Self::Project,
        Self::Level,
        Self::Tileset,
    ];

    /// Its name in the report.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Sheet => "sheet",
            Self::Export => "export",
            Self::Font => "font",
            Self::Page => "page",
            Self::Sidecar => "sidecar",
            Self::Group => "group",
            Self::Sound => "sound",
            Self::Music => "music",
            Self::Data => "data",
            Self::Prefab => "prefab",
            Self::Project => "project",
            Self::Level => "level",
            Self::Tileset => "tileset",
        }
    }
}

/// Why [`read`] refused a line, or [`write()`] a record. See
/// [`CodecError::CookReport`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ErrorKind {
    /// The line is longer than [`MAX_LINE_BYTES`].
    TooLong {
        /// The limit.
        limit: usize,
    },
    /// The line, or an input, is not an object.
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
    /// A run, kind, state or role that is not one of its names.
    UnknownName,
    /// A version newer than [`VERSION`].
    NewerVersion {
        /// The version found.
        found: i64,
    },
    /// A version below 1.
    BadVersion,
    /// A path, or a job's name, that [`is_path`] refuses.
    BadPath,
}

impl fmt::Display for ErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { limit } => write!(f, "the line is longer than {limit} bytes"),
            Self::NotAnObject => f.write_str("not an object"),
            Self::Missing => f.write_str("missing"),
            Self::Unknown => f.write_str("not a member of this record"),
            Self::WrongType { expected } => write!(f, "not {expected}"),
            Self::UnknownRecord => f.write_str("not the type of a record"),
            Self::UnknownName => f.write_str("not one of the names it takes"),
            Self::NewerVersion { found } => write!(
                f,
                "version {found} is newer than {VERSION}, the newest this reader takes"
            ),
            Self::BadVersion => f.write_str("not a version: versions start at 1"),
            Self::BadPath => f.write_str(
                "not a path below the folder: parts between `/`, none empty or ending in `.` or a \
                 space, with no `\\`, `:` or control character",
            ),
        }
    }
}

/// Whether `text` is a path the report may hold: below a folder, so that
/// joined to it, it names something inside it on every system. Its parts,
/// between `/`, are none of them empty, and none ends in `.` or a space
/// (which Windows drops, so `.. ` would be `..`), so none is `.` or `..`;
/// and they hold no `\`, `:` or control character. A job's name has the
/// same form.
///
/// Asset paths are all such paths, but not all such paths are asset paths:
/// a file the cook does not cook may be named `Read Me.txt`.
///
/// ```
/// use nadir_codec::cook_report::is_path;
///
/// assert!(is_path("sprites/Gem.png"));
/// assert!(is_path("Read Me.txt"));
/// assert!(!is_path("/etc/passwd"));
/// assert!(!is_path("sprites/../../secret"));
/// assert!(!is_path("sprites/.. /secret"));
/// assert!(!is_path("C:sprites"));
/// assert!(!is_path("sprites\\gem.png"));
/// assert!(!is_path(""));
/// ```
pub fn is_path(text: &str) -> bool {
    text.split('/').all(|part| {
        !part.is_empty()
            && !part.ends_with(['.', ' '])
            && !part
                .chars()
                .any(|c| c == '\\' || c == ':' || c.is_control())
    })
}

/// `record` as a line of the report, ending in `\n`. Its members are in
/// the order of the table in the [module docs](self), `type` first, as
/// compact JSON, so the same record always gives the same line.
///
/// # Errors
///
/// [`CodecError::CookReport`] with [`ErrorKind::BadVersion`] for a version
/// of 0 or newer than [`VERSION`], and [`ErrorKind::BadPath`] for a path or
/// a job's name that [`is_path`] refuses: the lines that [`read`] would
/// refuse, so that every line written reads back as its record.
pub fn write(record: &Record) -> Result<String, CodecError> {
    let text = |text: &str| Value::String(text.to_string());
    let path = |at: &str, value: &str| {
        if is_path(value) {
            Ok(text(value))
        } else {
            Err(error(at, ErrorKind::BadPath))
        }
    };
    let (kind, mut members) = match record {
        Record::Report { version, cook } => {
            if *version == 0 || *version > VERSION {
                return Err(error("version", ErrorKind::BadVersion));
            }
            (
                "report",
                vec![
                    ("version", Value::Int(i64::from(*version))),
                    ("cook", text(cook)),
                ],
            )
        }
        Record::Start { run } => ("start", vec![("run", text(run.name()))]),
        Record::Job(job) => {
            let mut inputs = Vec::with_capacity(job.inputs.len());
            for (index, input) in job.inputs.iter().enumerate() {
                inputs.push(Value::Object(vec![
                    (
                        "path".to_string(),
                        path(&format!("inputs[{index}].path"), &input.path)?,
                    ),
                    ("role".to_string(), text(input.role.name())),
                ]));
            }
            (
                "job",
                vec![
                    ("name", path("name", &job.name)?),
                    ("kind", text(job.kind.name())),
                    ("state", text(job.state.name())),
                    ("inputs", Value::Array(inputs)),
                ],
            )
        }
        Record::Skipped { path: file, reason } => (
            "skipped",
            vec![("path", path("path", file)?), ("reason", text(reason))],
        ),
        Record::Warning { message } => ("warning", vec![("message", text(message))]),
        Record::Failed {
            path: file,
            message,
        } => {
            let file = match file {
                Some(file) => path("path", file)?,
                None => Value::Null,
            };
            ("failed", vec![("path", file), ("message", text(message))])
        }
        Record::End { ok } => ("end", vec![("ok", Value::Bool(*ok))]),
    };
    members.insert(0, ("type", text(kind)));
    let object = Value::Object(
        members
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    );
    let mut line = json::to_string_compact(&object);
    line.push('\n');
    Ok(line)
}

/// Reads `line`, one line of the report, as its record, checking it as
/// the [module docs](self) say.
///
/// # Errors
///
/// - [`CodecError::CookReport`] with [`ErrorKind::TooLong`] for a line
///   longer than [`MAX_LINE_BYTES`], before it is parsed;
/// - [`CodecError::Json`] if the line is not JSON, or breaks `limits`;
/// - [`CodecError::CookReport`] if it is not a record, saying where: `at`
///   is the member, such as `inputs[2].role`, or empty for the line.
pub fn read(line: &str, limits: Limits) -> Result<Record, CodecError> {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    if line.len() > MAX_LINE_BYTES {
        return Err(CodecError::CookReport {
            at: String::new(),
            kind: ErrorKind::TooLong {
                limit: MAX_LINE_BYTES,
            },
        });
    }
    let value = json::parse(line, limits)?;
    let mut object = Members::of(&value, "")?;
    let kind = object.text("type")?;
    let record = match kind {
        "report" => {
            let found = object.take("version")?;
            let version = found.as_i64().ok_or_else(|| {
                error(
                    "version",
                    ErrorKind::WrongType {
                        expected: "a whole number",
                    },
                )
            })?;
            let version = match u32::try_from(version) {
                Ok(known) if (1..=VERSION).contains(&known) => known,
                _ if version < 1 => return Err(error("version", ErrorKind::BadVersion)),
                _ => {
                    return Err(error("version", ErrorKind::NewerVersion { found: version }));
                }
            };
            Record::Report {
                version,
                cook: object.text("cook")?.to_string(),
            }
        }
        "start" => Record::Start {
            run: object.name("run", &Run::ALL, |run| run.name())?,
        },
        "job" => Record::Job(Job {
            name: object.path("name")?,
            kind: object.name("kind", &Kind::ALL, |kind| kind.name())?,
            state: object.name("state", &State::ALL, |state| state.name())?,
            inputs: inputs(object.take("inputs")?)?,
        }),
        "skipped" => Record::Skipped {
            path: object.path("path")?,
            reason: object.text("reason")?.to_string(),
        },
        "warning" => Record::Warning {
            message: object.text("message")?.to_string(),
        },
        "failed" => {
            let path = if object.take("path")?.is_null() {
                None
            } else {
                Some(object.path("path")?)
            };
            Record::Failed {
                path,
                message: object.text("message")?.to_string(),
            }
        }
        "end" => Record::End {
            ok: object.take("ok")?.as_bool().ok_or_else(|| {
                error(
                    "ok",
                    ErrorKind::WrongType {
                        expected: "`true` or `false`",
                    },
                )
            })?,
        },
        _ => return Err(error("type", ErrorKind::UnknownRecord)),
    };
    object.finish()?;
    Ok(record)
}

/// A job's `inputs`: an array of objects, each of a path and a role.
fn inputs(value: &Value) -> Result<Vec<Input>, CodecError> {
    let items = value.as_array().ok_or_else(|| {
        error(
            "inputs",
            ErrorKind::WrongType {
                expected: "an array",
            },
        )
    })?;
    let mut inputs = list_for(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("inputs[{index}]");
        let mut object = Members::of(item, &at)?;
        inputs.push(Input {
            path: object.path("path")?,
            role: object.name("role", &Role::ALL, |role| role.name())?,
        });
        object.finish()?;
    }
    Ok(inputs)
}

/// A [`CodecError::CookReport`] at `at`.
fn error(at: &str, kind: ErrorKind) -> CodecError {
    CodecError::CookReport {
        at: at.to_string(),
        kind,
    }
}

/// An object's members, each taken at most once, so that what is left is
/// what the record does not have.
struct Members<'v> {
    /// Where the object is: empty for the line, or such as `inputs[2]`.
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

    /// The member `name`, a path ([`is_path`]).
    fn path(&mut self, name: &str) -> Result<String, CodecError> {
        let text = self.text(name)?;
        if is_path(text) {
            Ok(text.to_string())
        } else {
            Err(error(&self.at(name), ErrorKind::BadPath))
        }
    }

    /// The member `name`, a string that is the name of one of `all`.
    fn name<T: Copy>(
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
        let runs: Vec<&str> = Run::ALL.iter().map(|run| run.name()).collect();
        assert_eq!(runs, ["cook", "check"]);
        let kinds: Vec<&str> = Kind::ALL.iter().map(|kind| kind.name()).collect();
        assert_eq!(kinds, ["atlas", "sound", "data", "levels"]);
        let states: Vec<&str> = State::ALL.iter().map(|state| state.name()).collect();
        assert_eq!(states, ["fresh", "cooked", "stale", "failed"]);
        let mut roles: Vec<&str> = Role::ALL.iter().map(|role| role.name()).collect();
        assert_eq!(roles.len(), 14);
        roles.sort_unstable();
        roles.dedup();
        assert_eq!(roles.len(), 14, "each role's name differs from the others'");
    }

    #[test]
    fn a_member_s_place_is_named_inside_its_object() {
        let value = json::parse(r#"{"a": 1}"#, Limits::default()).expect("JSON");
        assert_eq!(Members::of(&value, "").expect("an object").at("a"), "a");
        assert_eq!(
            Members::of(&value, "inputs[2]")
                .expect("an object")
                .at("role"),
            "inputs[2].role"
        );
    }
}
