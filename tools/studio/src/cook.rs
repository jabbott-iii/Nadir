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

//! The cook, run on the open project as a process of its own (ADR-0070,
//! ADR-0109): `nadir-cook --watch --report <project>/assets
//! <project>/target/cooked`, which cooks the project, then again on each
//! change, and writes its report on its standard output.
//!
//! A thread reads the report a line at a time, each within the format's
//! bound, and sends what it read over a channel of at most [`CHANNEL`]
//! events, so a cook that writes faster than the studio reads waits for
//! it. The studio takes them in each frame ([`Cook::poll`]); when a run
//! ends, it lists the project's assets from it ([`catalog`]) and checks
//! the cooked files for broken references ([`references`]).
//!
//! The cook is stopped, and its thread joined, when another project opens,
//! when it is restarted, and when the studio quits.
//!
//! [`catalog`]: crate::catalog
//! [`references`]: crate::references

use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{SyncSender, TryRecvError};
use std::thread::{self, JoinHandle};
use std::{env, str};

use nadir::log::{info, warn};
use nadir_codec::Limits;
use nadir_codec::cook_report::{self, State};

use crate::catalog::Catalog;
use crate::inbox::{Inbox, inbox};
use crate::project::{self, Project};
use crate::references::{self, Problem};
use crate::report::{Change, Event, Phase, Refusal, Report};

/// The most events the channel from the reader holds.
const CHANNEL: usize = 1024;
/// The most events the studio takes in a frame, so that a long report
/// does not stall the window: the rest wait for the next frames.
const EVENTS_A_FRAME: usize = 4096;

/// The workspace's release build of the cook, which `cargo xtask cook`
/// makes.
const WORKSPACE_COOK: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/release");

/// The cook's program: `nadir-cook` beside the studio's, as a release
/// lays them out and as Cargo builds them in one profile; or else the
/// workspace's release build; or else `nadir-cook` on the `PATH`.
pub(crate) fn program() -> PathBuf {
    let name = format!("nadir-cook{}", env::consts::EXE_SUFFIX);
    let beside = env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(&name)));
    match beside {
        Some(path) if path.is_file() => path,
        _ => {
            let built = Path::new(WORKSPACE_COOK).join(&name);
            if built.is_file() { built } else { name.into() }
        }
    }
}

/// Reads the cook's report from `output` and sends each line's event to
/// `events`, then [`Event::Ended`], until the output ends or the studio
/// stops listening.
///
/// A line is read within `cook_report::MAX_LINE_BYTES` and its line break:
/// a longer one is refused, and passed over to its end.
pub(crate) fn read_report(mut output: impl BufRead, events: &SyncSender<Event>) {
    // At most the longest line and its `\r\n`.
    let most = cook_report::MAX_LINE_BYTES as u64 + 2;
    let mut bytes = Vec::new();
    let mut line = 0;
    let ended = loop {
        bytes.clear();
        let read = match (&mut output).take(most).read_until(b'\n', &mut bytes) {
            Ok(0) => break None,
            Ok(read) => read,
            Err(error) => break Some(format!("its output cannot be read: {error}")),
        };
        line += 1;
        let event = if !bytes.ends_with(b"\n") && read as u64 == most {
            if let Err(error) = output.skip_until(b'\n') {
                break Some(format!("its output cannot be read: {error}"));
            }
            Event::Refused {
                line,
                why: Refusal::TooLong,
            }
        } else {
            match str::from_utf8(&bytes) {
                Err(_) => Event::Refused {
                    line,
                    why: Refusal::NotUtf8,
                },
                Ok(text) => match cook_report::read(text, Limits::default()) {
                    Ok(record) => Event::Record { line, record },
                    Err(error) => Event::Refused {
                        line,
                        why: Refusal::Record(error),
                    },
                },
            }
        };
        if events.send(event).is_err() {
            // The studio stopped listening: it is stopping the cook.
            return;
        }
    };
    // Whether the studio still listens or not, this thread is done.
    let _ = events.send(Event::Ended(ended));
}

/// A running cook: its process, and the thread that reads its report.
struct Process {
    child: Child,
    events: Option<Inbox<Event>>,
    reader: Option<JoinHandle<()>>,
}

impl Process {
    /// Starts `program` watching `project`'s assets.
    fn start(program: &Path, project: &Project) -> io::Result<Self> {
        let mut child = Command::new(program)
            .args(["--watch", "--report"])
            .arg(project.assets())
            .arg(project.cooked())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        let output = child
            .stdout
            .take()
            .expect("the cook's standard output is piped");
        let (sender, events) = inbox(CHANNEL);
        let reader = thread::Builder::new()
            .name("cook report".to_string())
            .spawn(move || read_report(BufReader::new(output), &sender));
        match reader {
            Ok(reader) => Ok(Self {
                child,
                events: Some(events),
                reader: Some(reader),
            }),
            Err(error) => {
                // Best effort: the cook has nobody to read its report.
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    /// Stops the cook, if it still runs, and the thread reading it, and
    /// says how the cook ended, if the system says.
    fn stop(&mut self) -> Option<ExitStatus> {
        // An error here is a cook that has already ended.
        let _ = self.child.kill();
        // The reader may wait on a full channel: dropping the receiver ends
        // its wait, and the end of the output ends its read.
        self.events = None;
        if let Some(reader) = self.reader.take()
            && reader.join().is_err()
        {
            warn!("the thread reading the cook's report panicked");
        }
        match self.child.wait() {
            Ok(status) => Some(status),
            Err(error) => {
                warn!("the cook's end cannot be learned: {error}");
                None
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.reader.is_some() {
            self.stop();
        }
    }
}

/// Where the cook is, for the studio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// No project is open.
    NoProject,
    /// The project has no `assets` folder to cook.
    NoAssets,
    /// The cook could not be started, and why.
    NotStarted(String),
    /// The cook was started: its report says the rest.
    Started,
}

/// How a status dot shows the cook's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Light {
    /// Nothing to show: muted.
    Idle,
    /// Cooking, or a job is stale.
    Busy,
    /// Every job is up to date.
    Ok,
    /// It failed, stopped, or cannot be started or read.
    Error,
}

/// The cook of the open project, and what its report says.
pub(crate) struct Cook {
    /// The cook's program, or `None` for a studio that runs none: a test's.
    program: Option<PathBuf>,
    /// The project it cooks, if any.
    project: Option<Project>,
    process: Option<Process>,
    pub(crate) status: Status,
    pub(crate) report: Report,
    /// The project's assets, from the last run that listed any.
    pub(crate) catalog: Catalog,
    /// The broken references in the cooked files, after the last run.
    pub(crate) problems: Vec<Problem>,
    /// The package's length in bytes, after the last run, if it is there.
    pub(crate) package: Option<u64>,
    /// How many runs of the cook have ended in this studio, of any project:
    /// a preview opened before the last one ended reads older files.
    pub(crate) runs: u64,
}

impl Cook {
    /// A cook run by `program`, with no project yet.
    pub(crate) fn new(program: Option<PathBuf>) -> Self {
        Self {
            program,
            project: None,
            process: None,
            status: Status::NoProject,
            report: Report::new(),
            catalog: Catalog::default(),
            problems: Vec::new(),
            package: None,
            runs: 0,
        }
    }

    /// The project it cooks.
    pub(crate) fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// Cooks the project at `root`, stopping the cook of another; whether
    /// the project changed.
    pub(crate) fn follow(&mut self, root: Option<&Path>) -> bool {
        if self.project.as_ref().map(Project::root) == root {
            return false;
        }
        self.stop();
        self.project = root.map(Project::new);
        self.start();
        true
    }

    /// Stops the cook and starts it again, on the same project.
    pub(crate) fn restart(&mut self) {
        self.stop();
        self.start();
    }

    /// Starts the cook on the project, if it has assets.
    fn start(&mut self) {
        self.report = Report::new();
        self.catalog = Catalog::default();
        self.problems.clear();
        self.package = None;
        self.status = match (&self.project, &self.program) {
            (None, _) => Status::NoProject,
            (Some(project), _) if !project::has_assets(project.root()) => Status::NoAssets,
            (Some(_), None) => Status::NotStarted("this studio runs no cook".to_string()),
            (Some(project), Some(program)) => match Process::start(program, project) {
                Ok(process) => {
                    info!(
                        "studio: cooking `{}` with `{}`",
                        project.assets().display(),
                        program.display()
                    );
                    self.process = Some(process);
                    Status::Started
                }
                Err(error) => Status::NotStarted(format!(
                    "`{}` cannot be started: {error}; build it with `cargo xtask cook`, or put \
                     it beside the studio",
                    program.display()
                )),
            },
        };
    }

    /// Stops the cook, if it runs.
    pub(crate) fn stop(&mut self) {
        if let Some(mut process) = self.process.take() {
            process.stop();
        }
    }

    /// Takes in what the cook reported since the last frame: on each run's
    /// end, lists the assets and checks the references; on the end of its
    /// output, or a report that cannot be read, stops it.
    pub(crate) fn poll(&mut self) {
        let Some(process) = &mut self.process else {
            return;
        };
        let mut ended = false;
        for _ in 0..EVENTS_A_FRAME {
            let Some(events) = &process.events else {
                break;
            };
            let event = match events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ended = true;
                    break;
                }
            };
            ended |= matches!(event, Event::Ended(_));
            match self.report.take(event) {
                Change::None => {}
                Change::Broken => ended = true,
                Change::RunEnded => {
                    self.runs = self.runs.wrapping_add(1);
                    if let Some(run) = &self.report.last {
                        // A run that failed before its jobs leaves the list
                        // of the last that had them.
                        if run.ok || !run.jobs.is_empty() {
                            self.catalog = Catalog::of(run);
                        }
                        if let Some(project) = &self.project {
                            self.problems = references::check(&project.cooked());
                            self.package = fs::metadata(project.package())
                                .ok()
                                .filter(fs::Metadata::is_file)
                                .map(|metadata| metadata.len());
                        }
                    }
                }
            }
            if ended {
                break;
            }
        }
        if ended {
            let status = process.stop();
            self.process = None;
            let why = match status {
                Some(status) => format!("it ended with {status}"),
                None => "it ended".to_string(),
            };
            warn!("studio: the cook stopped: {why}");
            self.report.ended(why);
        }
    }

    /// The cook's state, by a status dot and a few words.
    pub(crate) fn light(&self) -> (Light, &'static str) {
        match &self.status {
            Status::NoProject => (Light::Idle, "cook idle"),
            Status::NoAssets => (Light::Idle, "cook idle: no assets folder"),
            Status::NotStarted(_) => (Light::Error, "cook not started"),
            Status::Started => match &self.report.phase {
                Phase::Waiting | Phase::Running => (Light::Busy, "cook running"),
                Phase::Broken(_) => (Light::Error, "cook report unreadable"),
                Phase::Ended(_) => (Light::Error, "cook stopped"),
                Phase::Watching => match &self.report.last {
                    Some(run) if !run.ok => (Light::Error, "cook failed"),
                    Some(run) if run.jobs.iter().any(|job| job.state == State::Stale) => {
                        (Light::Busy, "cook stale")
                    }
                    _ => (Light::Ok, "cook up to date"),
                },
            },
        }
    }
}

impl Drop for Cook {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests;
