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

//! The demo of the open project (roadmap M12.5; ADR-0070, ADR-0114): a
//! release build of the game with the facade's `diagnostics` feature,
//! which the studio builds with Cargo, or finds beside itself, and runs as
//! a process of its own, on the project's cooked files (`NADIR_ASSETS`).
//!
//! The demo writes its records, lines of `nadir_codec::diagnostics`
//! (ADR-0113), on its standard output; the studio reads them into a
//! [`Session`], saves them as the session's file in the project's
//! `target/sessions/`, and writes the settings it changes to the demo's
//! standard input. It keeps the last lines of the demo's standard error,
//! where the log goes too, and reads the crash report the engine names
//! there when the game panics. A session saved by an earlier run reopens
//! through the same reader.
//!
//! [`Demo::poll`] takes in each frame what came since the last, from
//! Cargo, the demo or a session's file. The demo, and any Cargo it runs,
//! is stopped when another project opens, when it is launched again, and
//! when the studio quits.

pub(crate) mod page;
pub(crate) mod pipes;
pub(crate) mod program;
pub(crate) mod session;

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::mpsc::{TryRecvError, TrySendError};
use std::thread::JoinHandle;
use std::time::SystemTime;

use nadir::log::{info, warn};
use nadir_codec::diagnostics::{self, Category, Control, Record, Severity};
use nadir_core::civil::DateTime;

use self::pipes::{Pipes, Process, Tool};
use self::program::{Message, Package, Source};
use self::session::{Change, Event, Filter, LEVELS, Session};
use crate::cook::Light;
use crate::inbox::Inbox;
use crate::project::Project;

/// The environment variable that names the folder a demo build reads its
/// assets from (ADR-0114): the facade's `NADIR_ASSETS`.
pub(crate) const ASSETS_VARIABLE: &str = "NADIR_ASSETS";
/// The most lines, events or settings the studio takes from each channel
/// in a frame, so that a demo that writes fast does not stall the window:
/// the rest wait for the next frames.
const EVENTS_A_FRAME: usize = 4096;
/// The most lines of a program's standard error that the studio keeps, the
/// last ones.
pub(crate) const MAX_ERRORS: usize = 200;
/// The most names of checks the studio keeps the settings of.
const MAX_CHECKS: usize = 1_000;
/// The most saved sessions the Demo page lists, the newest.
pub(crate) const MAX_LISTED: usize = 1_000;
/// The extension of a session's file: lines of JSON.
pub(crate) const SESSION_EXTENSION: &str = "jsonl";
/// The words the engine logs, on its standard error too, when a panic
/// wrote a crash report: the report's path follows them (M9.6, ADR-0114).
pub(crate) const CRASH_LINE: &str = "the game panicked; its crash report is ";
/// The longest crash report the studio reads.
pub(crate) const MAX_CRASH_BYTES: u64 = 1024 * 1024;

/// How the studio finds the program it runs as the demo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Launcher {
    /// As a project's demo is found (ADR-0114): the package its manifest
    /// marks, built with Cargo, or the demo shipped beside the studio.
    Find,
    /// This program, with these arguments: a test's stand-in.
    #[cfg_attr(not(test), expect(dead_code, reason = "only a test runs a stand-in"))]
    Program(PathBuf, Vec<OsString>),
    /// None: a test's studio, which launches nothing.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only a test's studio runs no demo")
    )]
    None,
}

/// How a demo ended by itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ending {
    /// What the system says of how it ended, such as `exit status: 101`.
    pub(crate) status: String,
    /// Its exit code; `None` where the system ended it, as by a signal.
    pub(crate) code: Option<i32>,
}

impl Ending {
    fn of(status: Option<ExitStatus>) -> Self {
        match status {
            Some(status) => Self {
                status: status.to_string(),
                code: status.code(),
            },
            None => Self {
                status: "an end the system does not say".to_string(),
                code: None,
            },
        }
    }
}

/// A crash report the demo named on its standard error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Crash {
    pub(crate) path: PathBuf,
    /// Its text, or why it cannot be read.
    pub(crate) text: Result<String, String>,
}

/// Where the demo is.
pub(crate) enum Stage {
    /// Not launched on this project yet.
    Idle,
    /// Cargo lists the project's packages, to find the demo.
    Finding {
        cargo: Process<Tool>,
        /// What it wrote on its standard output so far.
        output: String,
    },
    /// Cargo builds the demo.
    Building {
        cargo: Process<Tool>,
        package: Package,
        /// The program it built, once it says.
        program: Option<PathBuf>,
        /// Whether the build succeeded, once it says.
        success: Option<bool>,
    },
    /// The demo runs.
    Running {
        process: Process<Pipes>,
        /// Whether its records ended.
        ended: bool,
    },
    /// It could not be found, built or started, or its output could not be
    /// read on, and why.
    Failed(String),
    /// The studio stopped it.
    Stopped,
    /// It ended by itself.
    Ended(Ending),
}

/// The settings the studio sends the demo, kept from one launch to the
/// next while the studio runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    /// For each category of `Category::ALL`, whether its checks run, and
    /// the least severe finding sent, an index of `Severity::ALL`.
    pub(crate) categories: [(bool, usize); Category::ALL.len()],
    /// The log's level, an index of [`LEVELS`], if the studio set one: the
    /// game's own settings decide it until then.
    pub(crate) log: Option<usize>,
    /// The checks the demo's findings named, each on or off.
    pub(crate) checks: BTreeMap<String, bool>,
}

/// Each category's setting until the studio changes it, as the game starts:
/// on, and sending findings down to `info`.
const CATEGORY_DEFAULT: (bool, usize) = (true, Severity::ALL.len() - 1);

impl Default for Settings {
    fn default() -> Self {
        Self {
            categories: [CATEGORY_DEFAULT; Category::ALL.len()],
            log: None,
            checks: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// The control that sets the category at `index` of `Category::ALL`.
    pub(crate) fn category(&self, index: usize) -> Option<Control> {
        let category = *Category::ALL.get(index)?;
        let (on, level) = *self.categories.get(index)?;
        Some(Control::Category {
            category,
            on,
            level: Severity::ALL.get(level).copied().unwrap_or(Severity::Info),
        })
    }

    /// The control that sets the log's level, if the studio set one.
    pub(crate) fn log_level(&self) -> Option<Control> {
        let level = LEVELS.get(self.log?)?;
        Some(Control::LogLevel(*level))
    }

    /// What a demo just launched is sent: the studio's first line, then
    /// each setting that is not the game's default.
    fn controls(&self) -> Vec<Control> {
        let mut controls = vec![Control::Studio {
            version: diagnostics::VERSION,
            studio: concat!("nadir-studio ", env!("CARGO_PKG_VERSION")).to_string(),
        }];
        for (index, &setting) in self.categories.iter().enumerate() {
            if setting != CATEGORY_DEFAULT {
                controls.extend(self.category(index));
            }
        }
        controls.extend(self.log_level());
        for (name, &on) in &self.checks {
            if !on {
                controls.push(Control::Check {
                    name: name.clone(),
                    on,
                });
            }
        }
        controls
    }
}

/// A saved session the Demo page shows, and the thread still reading it.
pub(crate) struct Opened {
    /// Its file's name.
    pub(crate) name: String,
    pub(crate) session: Session,
    reader: Option<(Inbox<Event>, JoinHandle<()>)>,
}

impl Opened {
    /// Takes in what its reader read since the last frame; at the end of
    /// the file, or at a line it cannot read on, joins the reader.
    fn poll(&mut self) {
        let Some((events, _)) = &self.reader else {
            return;
        };
        let mut done = false;
        for _ in 0..EVENTS_A_FRAME {
            match events.try_recv() {
                Ok(event) => {
                    let ended = matches!(event, Event::Ended(_));
                    if self.session.take(event) == Change::Broken || ended {
                        done = true;
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.close();
        }
    }

    /// Stops reading: drops the channel, which ends the reader's wait on
    /// it, and joins it.
    fn close(&mut self) {
        if let Some((events, reader)) = self.reader.take() {
            drop(events);
            if reader.join().is_err() {
                warn!("studio: the thread reading a session panicked");
            }
        }
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.close();
    }
}

/// The demo of the open project, and its sessions.
pub(crate) struct Demo {
    launcher: Launcher,
    /// The project it runs on, if any.
    project: Option<Project>,
    pub(crate) stage: Stage,
    /// The program launched last, as the demo.
    pub(crate) program: Option<PathBuf>,
    /// The last [`MAX_ERRORS`] lines that Cargo or the demo wrote on its
    /// standard error.
    pub(crate) errors: VecDeque<String>,
    /// The records of the demo launched last.
    pub(crate) live: Session,
    /// Its session's file's name, if it has one.
    pub(crate) live_name: Option<String>,
    /// The last crash report the demo named.
    pub(crate) crash: Option<Crash>,
    pub(crate) settings: Settings,
    /// Settings not sent, as the demo did not take the ones before in
    /// time.
    pub(crate) unsent: u64,
    /// The project's saved sessions, newest first, at most [`MAX_LISTED`].
    pub(crate) sessions: Vec<String>,
    /// The saved session shown in place of the live one, if any.
    pub(crate) opened: Option<Opened>,
    /// The filter of the Log tab, which the session shown takes.
    pub(crate) filter: Filter,
}

impl Demo {
    /// A demo found as `launcher` says, with no project yet.
    pub(crate) fn new(launcher: Launcher) -> Self {
        Self {
            launcher,
            project: None,
            stage: Stage::Idle,
            program: None,
            errors: VecDeque::new(),
            live: Session::new(Filter::default()),
            live_name: None,
            crash: None,
            settings: Settings::default(),
            unsent: 0,
            sessions: Vec::new(),
            opened: None,
            filter: Filter::default(),
        }
    }

    /// Follows the project at `root`: another project stops the demo,
    /// forgets its records and lists the new one's sessions.
    pub(crate) fn follow(&mut self, root: Option<&Path>) {
        if self.project.as_ref().map(Project::root) == root {
            return;
        }
        self.stop();
        self.stage = Stage::Idle;
        self.project = root.map(Project::new);
        self.program = None;
        self.errors.clear();
        self.live = Session::new(self.filter.clone());
        self.live_name = None;
        self.crash = None;
        self.opened = None;
        self.list_sessions();
    }

    /// Whether a demo, or the Cargo that makes it, runs.
    pub(crate) fn is_running(&self) -> bool {
        matches!(
            self.stage,
            Stage::Finding { .. } | Stage::Building { .. } | Stage::Running { .. }
        )
    }

    /// Launches the demo on the project, stopping the one that runs: finds
    /// it, builds it if it is the project's package, then runs it.
    pub(crate) fn launch(&mut self) {
        self.stop();
        self.errors.clear();
        self.crash = None;
        self.unsent = 0;
        self.live = Session::new(self.filter.clone());
        self.live_name = None;
        self.opened = None;
        let Some(project) = &self.project else {
            self.stage = Stage::Failed("open a project first, to launch its demo".to_string());
            return;
        };
        let root = project.root().to_path_buf();
        self.stage = match self.launcher.clone() {
            Launcher::None => Stage::Failed("this studio runs no demo".to_string()),
            Launcher::Program(program, arguments) => self.start(&program, &arguments),
            Launcher::Find => match program::source(&root, program::shipped()) {
                Err(why) => Stage::Failed(why),
                Ok(Source::Program(program)) => self.start(&program, &[]),
                Ok(Source::Cargo) => {
                    let mut command = Command::new(program::cargo());
                    command.args(program::METADATA).current_dir(&root);
                    match pipes::start_tool(&mut command) {
                        Ok(cargo) => {
                            info!("studio: finding the demo of `{}`", root.display());
                            Stage::Finding {
                                cargo,
                                output: String::new(),
                            }
                        }
                        Err(error) => Stage::Failed(format!(
                            "Cargo cannot be started to build the demo: {error}"
                        )),
                    }
                }
            },
        };
    }

    /// Runs `program` with `arguments` as the demo, on the project's cooked
    /// files, saving its records to a new session's file.
    fn start(&mut self, program: &Path, arguments: &[OsString]) -> Stage {
        let Some(project) = &self.project else {
            return Stage::Failed("open a project first, to launch its demo".to_string());
        };
        let folder = project.sessions();
        let file = match new_session_file(&folder, SystemTime::now()) {
            Ok((name, file)) => {
                self.live_name = Some(name);
                Some(file)
            }
            Err(error) => {
                let why = format!(
                    "the session's file cannot be made in `{}`: {error}",
                    folder.display()
                );
                warn!("studio: {why}");
                self.live.take(Event::Unsaved(why));
                None
            }
        };
        let mut command = Command::new(program);
        command
            .args(arguments)
            .current_dir(project.root())
            .env(ASSETS_VARIABLE, project.cooked());
        let stage = match pipes::start_demo(&mut command, file, &self.settings.controls()) {
            Ok(process) => {
                info!(
                    "studio: the demo `{}` runs on `{}`",
                    program.display(),
                    project.cooked().display()
                );
                Stage::Running {
                    process,
                    ended: false,
                }
            }
            Err(error) => Stage::Failed(format!(
                "`{}` cannot be started: {error}",
                program.display()
            )),
        };
        self.program = Some(program.to_path_buf());
        self.list_sessions();
        stage
    }

    /// Stops the demo, or the Cargo that makes it, if one runs.
    pub(crate) fn stop(&mut self) {
        let stopped = match &mut self.stage {
            Stage::Finding { cargo, .. } | Stage::Building { cargo, .. } => {
                cargo.stop();
                true
            }
            Stage::Running { process, .. } => {
                process.stop();
                true
            }
            Stage::Idle | Stage::Failed(_) | Stage::Stopped | Stage::Ended(_) => false,
        };
        if stopped {
            self.stage = Stage::Stopped;
        }
    }

    /// Sends `control` to the demo, if it runs; a setting the demo has not
    /// room for is counted, not waited on.
    pub(crate) fn send(&mut self, control: Control) {
        let Stage::Running { process, .. } = &self.stage else {
            return;
        };
        if let Some(pipes) = &process.channels
            && let Err(TrySendError::Full(_)) = pipes.controls.try_send(control)
        {
            self.unsent += 1;
        }
    }

    /// The session shown: the saved one opened, or else the live one, with
    /// the Log tab's filter, its list of the entries shown made again if
    /// the filter changed.
    pub(crate) fn shown(&mut self) -> &mut Session {
        let session = match &mut self.opened {
            Some(opened) => &mut opened.session,
            None => &mut self.live,
        };
        if session.filter != self.filter {
            session.filter.clone_from(&self.filter);
        }
        session.refresh();
        session
    }

    /// Opens the saved session `name` of the project's, in place of the
    /// live one; or, with `None`, goes back to the live one.
    pub(crate) fn open(&mut self, name: Option<&str>) {
        let Some(name) = name else {
            self.opened = None;
            return;
        };
        if self
            .opened
            .as_ref()
            .is_some_and(|opened| opened.name == name)
        {
            return;
        }
        let mut session = Session::new(self.filter.clone());
        let reader = match self.session_path(name).map(File::open) {
            Some(Ok(file)) => match pipes::read_session(file) {
                Ok(reader) => Some(reader),
                Err(error) => {
                    session.take(Event::Ended(Some(format!("it cannot be read: {error}"))));
                    None
                }
            },
            Some(Err(error)) => {
                session.take(Event::Ended(Some(format!("it cannot be opened: {error}"))));
                None
            }
            None => {
                session.take(Event::Ended(Some("it is not a session's file".to_string())));
                None
            }
        };
        self.opened = Some(Opened {
            name: name.to_string(),
            session,
            reader,
        });
    }

    /// The path of the session's file `name`: a name of the folder alone,
    /// with the sessions' extension.
    fn session_path(&self, name: &str) -> Option<PathBuf> {
        let project = self.project.as_ref()?;
        let plain = Path::new(name).file_name().is_some_and(|file| file == name)
            && Path::new(name)
                .extension()
                .is_some_and(|extension| extension == SESSION_EXTENSION);
        plain.then(|| project.sessions().join(name))
    }

    /// Lists the project's saved sessions, newest first, but this run's
    /// own, which the list shows as this run.
    pub(crate) fn list_sessions(&mut self) {
        self.sessions.clear();
        let Some(project) = &self.project else {
            return;
        };
        // A folder not made yet holds no sessions.
        let Ok(entries) = fs::read_dir(project.sessions()) else {
            return;
        };
        for entry in entries.flatten() {
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            let name = entry.file_name();
            if let (true, Some(name)) = (is_file, name.to_str())
                && Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension == SESSION_EXTENSION)
                && !name.starts_with('.')
                && self.live_name.as_deref() != Some(name)
            {
                self.sessions.push(name.to_string());
            }
        }
        // The names start with their times, so the newest sort last.
        self.sessions.sort_unstable_by(|a, b| b.cmp(a));
        self.sessions.truncate(MAX_LISTED);
    }

    /// Takes in what came since the last frame: Cargo's output, the demo's
    /// records and standard error, and a saved session's lines; moves on
    /// when Cargo or the demo ends.
    pub(crate) fn poll(&mut self) {
        if let Some(opened) = &mut self.opened {
            opened.poll();
        }
        // Out of `self` while it is polled, which uses the rest of `self`.
        let mut stage = std::mem::replace(&mut self.stage, Stage::Idle);
        let next = match &mut stage {
            Stage::Finding { cargo, output } => {
                let ended = cargo.channels.as_ref().is_some_and(|tool| {
                    take_tool(tool, &mut self.errors, |line| {
                        if output.len() + line.len() <= pipes::MAX_CARGO_LINE {
                            output.push_str(&line);
                        }
                    })
                });
                match ended.then(|| cargo.exited()).flatten() {
                    None => None,
                    Some(status) => {
                        let output = std::mem::take(output);
                        cargo.stop();
                        Some(self.found(status, &output))
                    }
                }
            }
            Stage::Building {
                cargo,
                package,
                program,
                success,
            } => {
                let ended = cargo.channels.as_ref().is_some_and(|tool| {
                    take_tool(tool, &mut self.errors, |line| {
                        match program::message(&line, package) {
                            Message::Program(path) => *program = Some(path),
                            Message::Finished(done) => *success = Some(done),
                            Message::Other => {}
                        }
                    })
                });
                match ended.then(|| cargo.exited()).flatten() {
                    None => None,
                    Some(status) => {
                        cargo.stop();
                        Some(Next::Built(
                            match (status.success(), *success, program.take()) {
                                (true, Some(true), Some(program)) => Built::Program(program),
                                (true, Some(true), None) => Built::Failed(format!(
                                    "Cargo built no program `{}`",
                                    package.program
                                )),
                                _ => Built::Failed(format!(
                                    "the demo's build failed ({status}): Cargo's output, below, says \
                                 why"
                                )),
                            },
                        ))
                    }
                }
            }
            Stage::Running { process, ended } => self.take_demo_lines(process, ended),
            Stage::Idle | Stage::Failed(_) | Stage::Stopped | Stage::Ended(_) => None,
        };
        self.stage = stage;
        match next {
            None => {}
            Some(Next::Stage(stage)) => self.stage = *stage,
            Some(Next::Built(Built::Program(program))) => self.stage = self.start(&program, &[]),
            Some(Next::Built(Built::Failed(why))) => self.stage = Stage::Failed(why),
        }
    }

    /// What `cargo metadata`'s end and `output` say: the build of the demo
    /// it found, or why there is none.
    fn found(&mut self, status: ExitStatus, output: &str) -> Next {
        if !status.success() {
            return Next::Stage(Box::new(Stage::Failed(format!(
                "Cargo cannot list the project's packages ({status}): its output, below, says why"
            ))));
        }
        let package = match program::marked(output) {
            Ok(package) => package,
            Err(why) => return Next::Stage(Box::new(Stage::Failed(why))),
        };
        let Some(project) = &self.project else {
            return Next::Stage(Box::new(Stage::Idle));
        };
        let mut command = Command::new(program::cargo());
        command
            .args(program::build_arguments(&package))
            .current_dir(project.root());
        Next::Stage(Box::new(match pipes::start_tool(&mut command) {
            Ok(cargo) => {
                info!("studio: building the demo, `{}`", package.name);
                Stage::Building {
                    cargo,
                    package,
                    program: None,
                    success: None,
                }
            }
            Err(error) => Stage::Failed(format!(
                "Cargo cannot be started to build the demo: {error}"
            )),
        }))
    }

    /// Takes in the demo's records and standard error since the last
    /// frame; the stage that follows, once its records cannot be read on,
    /// or it ended and its pipes are read to their ends.
    fn take_demo_lines(&mut self, process: &mut Process<Pipes>, ended: &mut bool) -> Option<Next> {
        let pipes = process.channels.as_ref()?;
        let mut broken = false;
        for _ in 0..EVENTS_A_FRAME {
            match pipes.events.try_recv() {
                Ok(event) => {
                    if let Event::Record {
                        record: Record::Finding(finding),
                        ..
                    } = &event
                        && !self.settings.checks.contains_key(&finding.check)
                        && self.settings.checks.len() < MAX_CHECKS
                    {
                        self.settings.checks.insert(finding.check.clone(), true);
                    }
                    *ended |= matches!(event, Event::Ended(_));
                    if self.live.take(event) == Change::Broken {
                        broken = true;
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    *ended = true;
                    break;
                }
            }
        }
        if broken {
            process.stop();
            let why = self.live.broken.clone().unwrap_or_default();
            warn!("studio: the demo was stopped: {why}");
            return Some(Next::Stage(Box::new(Stage::Failed(format!(
                "The studio stopped the demo: {why}."
            )))));
        }
        let errors_ended = take_lines(&pipes.err, |line| {
            if let Some(path) = line.split_once(CRASH_LINE).map(|(_, path)| path.trim()) {
                let path = PathBuf::from(path);
                let text = read_crash(&path);
                self.crash = Some(Crash { path, text });
            }
            keep(&mut self.errors, line);
        });
        if !(*ended && errors_ended) {
            return None;
        }
        let status = process.exited()?;
        process.stop();
        let ending = Ending::of(Some(status));
        info!("studio: the demo ended: {}", ending.status);
        Some(Next::Stage(Box::new(Stage::Ended(ending))))
    }

    /// The demo's state, by a status dot and a few words.
    pub(crate) fn light(&self) -> (Light, &'static str) {
        match &self.stage {
            Stage::Idle | Stage::Stopped => (Light::Idle, "demo stopped"),
            Stage::Finding { .. } | Stage::Building { .. } => (Light::Busy, "demo building"),
            Stage::Running { .. } => (Light::Ok, "demo running"),
            Stage::Failed(_) => (Light::Error, "demo failed"),
            Stage::Ended(_) if self.crash.is_some() => (Light::Error, "demo crashed"),
            Stage::Ended(ending) => match ending.code {
                Some(0) => (Light::Idle, "demo ended"),
                Some(_) => (Light::Error, "demo failed"),
                None => (Light::Error, "demo killed"),
            },
        }
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What a frame's poll moves the demo on to: boxed, as a stage holds a
/// process, which is large on some systems, and a move on is rare.
enum Next {
    Stage(Box<Stage>),
    Built(Built),
}

/// What a build of the demo gave.
enum Built {
    Program(PathBuf),
    Failed(String),
}

/// Takes the lines Cargo wrote since the last frame: each line of its
/// standard output to `out`, and each of its standard error kept in
/// `errors`; whether both ended.
fn take_tool(tool: &Tool, errors: &mut VecDeque<String>, out: impl FnMut(String)) -> bool {
    let out_ended = take_lines(&tool.out, out);
    let err_ended = take_lines(&tool.err, |line| keep(errors, line));
    out_ended && err_ended
}

/// Takes at most [`EVENTS_A_FRAME`] lines from `lines` into `each`; whether
/// the thread sending them has ended, and all it sent is taken.
fn take_lines(lines: &Inbox<String>, mut each: impl FnMut(String)) -> bool {
    for _ in 0..EVENTS_A_FRAME {
        match lines.try_recv() {
            Ok(line) => each(line),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => return true,
        }
    }
    false
}

/// Keeps `line` among the last [`MAX_ERRORS`] lines of `errors`.
fn keep(errors: &mut VecDeque<String>, line: String) {
    if errors.len() == MAX_ERRORS {
        errors.pop_front();
    }
    errors.push_back(line);
}

/// The text of the crash report at `path`, a file of at most
/// [`MAX_CRASH_BYTES`], what is not UTF-8 replaced; or why it cannot be
/// read.
pub(crate) fn read_crash(path: &Path) -> Result<String, String> {
    // The path's kind is read before it is opened, as Windows will not open
    // a folder as a file, where Linux and macOS open it and say what it is.
    let kind = fs::metadata(path).map_err(|error| format!("it cannot be opened: {error}"))?;
    if !kind.is_file() {
        return Err("it is not a file".to_string());
    }
    let file = File::open(path).map_err(|error| format!("it cannot be opened: {error}"))?;
    let length = file
        .metadata()
        .map_err(|error| format!("it cannot be read: {error}"))?
        .len();
    if length > MAX_CRASH_BYTES {
        return Err(format!(
            "it is longer than {} KiB, the most the studio reads",
            MAX_CRASH_BYTES / 1024
        ));
    }
    let mut bytes = Vec::new();
    file.take(MAX_CRASH_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("it cannot be read: {error}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The name of a session's file for a demo launched at `time`, in UTC:
/// `2026-12-14_20-41-07.jsonl`, or with `-2` and on after the time when a
/// session of that second is there already.
pub(crate) fn session_name(time: SystemTime, taken: u32) -> String {
    let time = DateTime::from_system_time(time);
    let stamp = format!(
        "{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
        time.year, time.month, time.day, time.hour, time.minute, time.second
    );
    match taken {
        0 | 1 => format!("{stamp}.{SESSION_EXTENSION}"),
        taken => format!("{stamp}-{taken}.{SESSION_EXTENSION}"),
    }
}

/// Makes a new session's file in `folder`, and the folder if need be, for a
/// demo launched at `time`: its name, and the file.
///
/// # Errors
///
/// The folder cannot be made, or no new file of the second's names can be.
fn new_session_file(folder: &Path, time: SystemTime) -> io::Result<(String, File)> {
    fs::create_dir_all(folder)?;
    let mut last = None;
    for taken in 1..=100 {
        let name = session_name(time, taken);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(folder.join(&name))
        {
            Ok(file) => return Ok((name, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = Some(error),
            Err(error) => return Err(error),
        }
    }
    Err(last.unwrap_or_else(|| io::Error::other("no name is free")))
}

#[cfg(test)]
pub(crate) mod tests;
