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

//! Crash reports: what the game was and did when it panicked, written into
//! the `crashes` folder of the game's data folder, and told of on the next
//! launch (`docs/05-release.md`, "Crash reporting"). On Windows, a crash
//! that no panic reports, such as an access violation, writes a crash dump
//! there too.
//!
//! [`install`] sets the panic hook and the crash dump handler, once in a
//! process, and [`App::run`] calls it first. The hook writes a report for
//! each of the process's first [`MOST_REPORTS`] panics, on any thread, and
//! the handler a dump, and each names its file in `unseen.txt` beside it;
//! [`tell_of_unseen`] tells the player of those on the next launch. A panic
//! that ends `App::run` is told of by [`run_reporting`] once the window has
//! closed.
//!
//! [`App::run`]: crate::App::run

use std::any::Any;
use std::backtrace::Backtrace;
use std::collections::VecDeque;
use std::env::{self, consts};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, Once, PoisonError, TryLockError};
use std::thread::{self, ThreadId};
use std::time::{Duration, SystemTime};

use nadir_core::civil::DateTime;
use nadir_core::log::{self, error, warn};
use nadir_platform::{
    CrashDump, UserDirs, os_description, program_load_address, set_crash_dump_handler,
    show_error_dialog, show_error_dialog_with_folder, user_dirs,
};

use crate::{Config, regular_file};

/// The folder of the crash reports, in the game's data folder.
pub(crate) const FOLDER: &str = "crashes";

/// The file in [`FOLDER`] that names the reports and dumps the player has
/// not been told of, one file name a line, oldest first.
const UNSEEN: &str = "unseen.txt";

/// The extension of a crash report's file.
const REPORT: &str = "txt";

/// The extension of a crash dump's file.
const DUMP: &str = "dmp";

/// How many of the log's last records a report holds.
const LOG_RECORDS: usize = 200;

/// The most bytes of the panic's message, and of each of the log's records,
/// that a report holds, before the `…` that says the rest was cut: a
/// record can quote a file, and is as long as its quote. The 200 records
/// then take about 820 KB at most, so a report stays under about 1 MB,
/// unless its backtrace, which is not cut, is longer than usual.
const MOST_RECORD_BYTES: usize = 4 * 1024;

/// The most panics of one process that get a report. A run that panics
/// again and again, as an asset worker does for each asset whose decoding
/// panics, mostly repeats itself, and the first reports hold what the rest
/// would. Eight leave room for the panics of several threads, such as a
/// worker's, the audio thread's and the one that ends `App::run`, and keep
/// a run's reports to about 8 MB, each under about 1 MB
/// ([`MOST_RECORD_BYTES`]). A later panic gets no report, and the first of
/// them logs one line that says so.
const MOST_REPORTS: u32 = 8;

/// The most read of [`UNSEEN`], from its end: a name is about 25 bytes, so
/// some 2,600 names.
const MAX_UNSEEN_BYTES: u64 = 64 * 1024;

/// How many reports one second's time stamp names: `<stamp>.txt`, then
/// `<stamp>-2.txt` and on.
const MAX_SAME_SECOND: u32 = 100;

/// The engine's version: the workspace's (`docs/05-release.md`,
/// "Versioning").
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long a panic or a crash waits for the log's threads to write what
/// was logged ([`log::Writer`]), as the process can end right after: as long
/// as the end of [`App::run`](crate::App::run) does.
const LOG_WAIT: Duration = Duration::from_secs(30);

/// How long a panic waits for them before the hook set before the engine's
/// prints its message, only so that stderr shows it after the records that
/// led to it. It is shorter because the report is written after it, and
/// stderr's thread may get nowhere: the thread that panics holds stderr's
/// lock itself when a `Display` that `eprintln!` calls panics.
const ORDER_WAIT: Duration = Duration::from_secs(5);

/// The build's git hash, if whatever built it said (roadmap M11.1).
const BUILD_HASH: Option<&str> = option_env!("NADIR_BUILD_HASH");

/// What a report says of the game and the system, set by [`install`].
static CONTEXT: Mutex<Option<Context>> = Mutex::new(None);

/// Sets the panic hook and the crash dump handler once in the process.
static HOOK: Once = Once::new();

/// How many panics the hook has taken in this process, those past
/// [`MOST_REPORTS`] too ([`count_panic`]).
static PANICS: AtomicU32 = AtomicU32::new(0);

/// The last [`MOST_REPORTS`] panics the hook took, on any thread, the latest
/// last.
static LAST_PANICS: Mutex<VecDeque<Reported>> = Mutex::new(VecDeque::new());

/// A panic, and what came of its report.
struct Reported {
    /// The panic's message ([`message`]), in full.
    message: String,
    /// The thread that panicked.
    thread: ThreadId,
    /// Where its report was written, or why it was not.
    report: Result<PathBuf, String>,
}

/// Keeps what came of the report of a panic with `message`.
fn keep(message: &str, report: Result<PathBuf, String>) {
    let mut last = last_panics();
    if last.len() == MOST_REPORTS as usize {
        last.pop_front();
    }
    last.push_back(Reported {
        message: message.to_string(),
        thread: thread::current().id(),
        report,
    });
}

fn last_panics() -> MutexGuard<'static, VecDeque<Reported>> {
    LAST_PANICS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a panic said, if its payload is text.
fn message(text: Option<&str>) -> &str {
    text.unwrap_or("(a payload that is not text)")
}

/// What a report says besides the panic, and where it goes.
#[derive(Clone, Debug)]
struct Context {
    /// The folder of the reports, or why there is none.
    folder: Result<PathBuf, String>,
    /// The game, and who made it.
    game: String,
    /// The system ([`os_description`]).
    os: String,
    /// The program: its file's name, its target and its load address
    /// ([`describe_program`]).
    program: String,
    /// The GPU, once the device is made ([`set_gpu`]).
    gpu: String,
    /// The player's folders, each with the placeholder a report shows in
    /// its place, the longest first ([`private_folders`]).
    private: Vec<(String, &'static str)>,
}

/// Starts writing a crash report for each of the process's first
/// [`MOST_REPORTS`] panics, into the `crashes` folder of the data folder of
/// `config`'s game, and keeps the panic hook that was set before, which
/// runs first; and, on Windows, a crash dump for a crash that no panic
/// reports. A second call keeps the hook and the handler, and
/// changes the game they report.
pub(crate) fn install(config: &Config) {
    let dirs = user_dirs(&config.studio, &config.game);
    let folder = dirs
        .as_ref()
        .map(|dirs| dirs.data.join(FOLDER))
        .map_err(ToString::to_string);
    install_context(Context {
        folder,
        game: format!("{}, by {}", config.game, config.studio),
        os: os_description(),
        program: this_program(),
        gpu: "not known: there was no GPU device yet".to_string(),
        private: private_folders(dirs.as_ref().ok(), env::home_dir().as_deref()),
    });
}

/// The folders whose paths hold the player's user name
/// (`/home/<name>/.local/share/<game>`, `C:\Users\<name>\AppData\...`), each
/// with the placeholder a report shows in its place: the game's data
/// folder `<data>`, its logs folder `<logs>`, its config folder `<config>`
/// ([`user_dirs`]), and the home folder `<home>`. The longest come first,
/// so that a folder inside another is replaced whole; a folder that is
/// another's too is kept once, and an empty one or a root (`/`, `C:\`),
/// which would hide every path, not at all.
fn private_folders(dirs: Option<&UserDirs>, home: Option<&Path>) -> Vec<(String, &'static str)> {
    let named = dirs
        .into_iter()
        .flat_map(|dirs| {
            [
                (dirs.data.as_path(), "<data>"),
                (dirs.logs.as_path(), "<logs>"),
                (dirs.config.as_path(), "<config>"),
            ]
        })
        .chain(home.map(|home| (home, "<home>")));
    let mut private: Vec<(String, &'static str)> = Vec::new();
    for (folder, placeholder) in named {
        let shown = folder.display().to_string();
        if folder.file_name().is_some() && !private.iter().any(|(kept, _)| *kept == shown) {
            private.push((shown, placeholder));
        }
    }
    // Stable: of two as long, the first named stays first.
    private.sort_by_key(|(folder, _)| std::cmp::Reverse(folder.len()));
    private
}

/// `text` with each of the `private` folders' paths, as `Path::display`
/// shows them, replaced by its placeholder, in their order.
fn without_private(text: &str, private: &[(String, &'static str)]) -> String {
    let mut text = text.to_string();
    for (folder, placeholder) in private {
        if text.contains(folder.as_str()) {
            text = text.replace(folder.as_str(), placeholder);
        }
    }
    text
}

/// What a report says of this program ([`describe_program`]).
fn this_program() -> String {
    let exe = env::current_exe().ok();
    let name = exe
        .as_deref()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy());
    describe_program(name.as_deref(), program_load_address())
}

/// What a report says of the program named `name`, loaded at
/// `load_address`: its file's name, without the folder, which can hold the
/// player's user name; its target, as the processor's architecture and the
/// system (`x86_64-linux`); and the load address, for `cargo xtask
/// symbolicate` to make each frame's address an offset into the file
/// (`docs/05-release.md`, "Symbolication").
fn describe_program(name: Option<&str>, load_address: Option<usize>) -> String {
    let name = name.unwrap_or("an unknown program");
    let target = format!("{}-{}", consts::ARCH, consts::OS);
    match load_address {
        Some(address) => format!("{name}, {target}, loaded at {address:#x}"),
        None => format!("{name}, {target}, loaded at an unknown address"),
    }
}

fn install_context(context: Context) {
    *lock() = Some(context);
    HOOK.call_once(|| {
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| hook(info, &previous, ORDER_WAIT)));
        if let Err(error) = set_crash_dump_handler(write_dump) {
            warn!("crashes that no panic reports will write no crash dump: {error}");
        }
    });
}

/// The panic hook: runs `previous`, the one set before it, once the log is
/// written or after `order_wait`, then writes the report.
fn hook(info: &PanicHookInfo<'_>, previous: &dyn Fn(&PanicHookInfo<'_>), order_wait: Duration) {
    log::flush(order_wait);
    previous(info);
    report(info);
    // Where the panic aborts, nothing runs after its hook.
    log::flush(LOG_WAIT);
}

/// Sets what the reports say of the GPU: its renderer, maker and version,
/// or why there is no device.
pub(crate) fn set_gpu(description: String) {
    if let Some(context) = lock().as_mut() {
        context.gpu = description;
    }
}

/// Tells the player of the reports and dumps written since they were last
/// told, if any, in the log and with [`show_error_dialog_with_folder`],
/// which offers to open the folder on Windows; and forgets them.
pub(crate) fn tell_of_unseen(title: &str) {
    let Some(folder) = lock()
        .as_ref()
        .and_then(|context| context.folder.clone().ok())
    else {
        return;
    };
    if let Some(message) = take_unseen(&folder) {
        warn!("{message}");
        show_error_dialog_with_folder(title, &message, &folder);
    }
}

/// What the player is told of the reports and dumps named in [`UNSEEN`] in
/// `folder`, if any; and forgets them, removing the file. What fails is
/// logged.
fn take_unseen(folder: &Path) -> Option<String> {
    let list = folder.join(UNSEEN);
    let reports = match read_unseen(folder) {
        Ok(reports) => reports?,
        Err(error) => {
            warn!(
                "the crash reports not told of yet are not known: {} could not be read: {error}",
                list.display()
            );
            return None;
        }
    };
    if let Err(error) = fs::remove_file(&list) {
        warn!(
            "{} could not be removed, so its crash reports are told of again next time: {error}",
            list.display()
        );
    }
    unseen_notice(&reports)
}

/// Runs `run`, and returns what it returns. If it panics, the player is
/// told with [`show_error_dialog`], once unwinding out of `run` has dropped
/// what it held (the window, in `App::run`), that the game crashed and where
/// the panic's report is; then the panic unwinds on.
///
/// The panic may have begun on another thread: the parallel schedule catches
/// one in a system on a worker, and goes on with it on this thread, where no
/// hook runs again. So the report is found by the panic's message, this
/// thread's first.
///
/// The dialog is not shown from the hook: that would show it for panics the
/// engine survives, and on Windows a message box runs the thread's window
/// messages, the game's window among them, in the middle of the panic.
pub(crate) fn run_reporting<R>(title: &str, run: impl FnOnce() -> R) -> R {
    run_reporting_with(show_error_dialog, title, run)
}

/// [`run_reporting`], which tells the player with `show`, given the title
/// and the message. The crash test's child process passes a `show` that
/// only writes to stderr: on Windows, [`show_error_dialog`]'s message box
/// would wait for a click that never comes on a test machine.
fn run_reporting_with<R>(show: fn(&str, &str), title: &str, run: impl FnOnce() -> R) -> R {
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(result) => result,
        Err(payload) => {
            show(title, &panic_notice(payload.as_ref()));
            panic::resume_unwind(payload)
        }
    }
}

/// What [`run_reporting`] tells the player of the panic that carries
/// `payload`: of the last one the hook took with its message, on this thread
/// if there is one, or else on another.
fn panic_notice(payload: &(dyn Any + Send)) -> String {
    let text = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied());
    let message = message(text);
    let here = thread::current().id();
    let last = last_panics();
    let said = || last.iter().rev().filter(|panic| panic.message == message);
    let reported = said()
        .find(|panic| panic.thread == here)
        .or_else(|| said().next());
    match reported.map(|panic| &panic.report) {
        Some(Ok(path)) => format!("The game crashed. Its crash report is {}.", path.display()),
        Some(Err(why)) => format!("The game crashed, and its crash report was not written: {why}."),
        None => "The game crashed.".to_string(),
    }
}

/// The panic hook's work: writes the report of `info`, names it in
/// [`UNSEEN`], and logs where it is; or, past the process's first
/// [`MOST_REPORTS`] panics, writes none, and at the first panic past them
/// logs one line that says so.
fn report(info: &PanicHookInfo<'_>) {
    let now = SystemTime::now();
    let before = count_panic(&PANICS);
    if before >= MOST_REPORTS {
        let why =
            format!("this run reported {MOST_REPORTS} panics before it, the most one run reports");
        if before == MOST_REPORTS {
            let location = info.location().map_or_else(
                || "an unknown place".to_string(),
                |location| location.to_string(),
            );
            error!(
                "the game panicked at {location}, and its crash report was not written: {why}; \
                 no later panic of the run gets one either"
            );
        }
        keep(message(info.payload_as_str()), Err(why));
        return;
    }
    let Some(context) = lock().clone() else {
        return;
    };
    let folder = context.folder.clone();
    let report = Report::new(info, context, now);
    let written = folder.and_then(|folder| {
        write_report(&folder, &report.to_string(), now).map_err(|error| error.to_string())
    });
    match &written {
        Ok(path) => error!("the game panicked; its crash report is {}", path.display()),
        // The log's records stay out of the log's copy: they are in the log
        // already, and the next report's records would hold this one, each
        // report twice the size of the one before.
        Err(why) => error!(
            "the game panicked, and its crash report was not written ({why}):\n{}",
            WithoutLog(&report)
        ),
    }
    keep(message(info.payload_as_str()), written);
}

/// How many panics `count` counted before this one, which it counts too, up
/// to `u32::MAX`.
fn count_panic(count: &AtomicU32) -> u32 {
    // Each panic needs a number of its own, which any ordering gives: no
    // other memory is handed from one panic's thread to another's by it.
    count.update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        n.saturating_add(1)
    })
}

/// The context, whatever a panic did while it was held: nothing here
/// leaves it half changed.
fn lock() -> MutexGuard<'static, Option<Context>> {
    CONTEXT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One crash report's parts.
#[derive(Debug)]
struct Report {
    context: Context,
    time: DateTime,
    thread: String,
    location: String,
    message: String,
    backtrace: String,
    log: Vec<String>,
}

impl Report {
    /// The report of `info`, with the backtrace of the thread now and the
    /// log's last records, as it is written ([`Report::for_writing`]).
    fn new(info: &PanicHookInfo<'_>, context: Context, now: SystemTime) -> Self {
        let thread = thread::current();
        Self {
            context,
            time: DateTime::from_system_time(now),
            thread: thread.name().unwrap_or("unnamed").to_string(),
            location: info.location().map_or_else(
                || "an unknown place".to_string(),
                |location| location.to_string(),
            ),
            message: message(info.payload_as_str()).to_string(),
            // In full, as `RUST_BACKTRACE=full` prints it: every frame, each
            // with its address, which `cargo xtask symbolicate` looks up.
            backtrace: format!("{:#}", Backtrace::force_capture()),
            log: log::tail(LOG_RECORDS),
        }
        .for_writing()
    }

    /// The report as it is written: without the player's folders
    /// ([`Report::without_private`]), then with its panic's message and each
    /// of its log's records cut ([`cut_long`]).
    ///
    /// The cut comes after the placeholders: a cut can split a folder's
    /// path, which then no longer matches the folder and would show a part
    /// of the player's user name, while a cut after them only takes text
    /// away. The placeholders cost a pass over each whole record, which
    /// [`log::tail`] has copied whole already.
    fn for_writing(self) -> Self {
        let mut report = self.without_private();
        cut_long(&mut report.message);
        for record in &mut report.log {
            cut_long(record);
        }
        report
    }

    /// The report with the paths of the player's folders in its panic's
    /// message and its log's records replaced by placeholders
    /// ([`private_folders`]): records of the log file, the saves, the
    /// settings and the last crash's report name them, and they hold the
    /// player's user name, which a report leaves out, as its `Program:`
    /// line does.
    fn without_private(mut self) -> Self {
        self.message = without_private(&self.message, &self.context.private);
        for record in &mut self.log {
            *record = without_private(record, &self.context.private);
        }
        self
    }
}

/// The report as it is written: a header of the game, the build, the time,
/// the system and the GPU; then the panic, the backtrace and the log.
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_head(f)?;
        match self.log.len() {
            1 => writeln!(f, "The log's last record:")?,
            n => writeln!(f, "The log's last {n} records:")?,
        }
        for record in &self.log {
            writeln!(f, "{record}")?;
        }
        Ok(())
    }
}

/// Cuts `text` to its first [`MOST_RECORD_BYTES`] bytes, or fewer, so that
/// no character is split, and adds `…`; leaves it whole if it holds no
/// more.
fn cut_long(text: &mut String) {
    if text.len() > MOST_RECORD_BYTES {
        text.truncate(text.floor_char_boundary(MOST_RECORD_BYTES));
        text.push('…');
    }
}

/// A report without the log's records, for the log itself.
struct WithoutLog<'a>(&'a Report);

impl fmt::Display for WithoutLog<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.write_head(f)?;
        write!(f, "The log's last records: the log's, before this one.")
    }
}

impl Report {
    /// Writes everything but the log's records: the header, the panic and
    /// the backtrace, each followed by a blank line.
    fn write_head(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Nadir crash report")?;
        writeln!(f)?;
        writeln!(f, "Game:    {}", self.context.game)?;
        writeln!(f, "Engine:  {}", engine())?;
        writeln!(f, "Time:    {}", self.time)?;
        writeln!(f, "System:  {}", self.context.os)?;
        writeln!(f, "GPU:     {}", self.context.gpu)?;
        writeln!(f, "Thread:  {}", self.thread)?;
        writeln!(f, "Program: {}", self.context.program)?;
        writeln!(f)?;
        writeln!(f, "The panic, at {}:", self.location)?;
        // Each of the message's lines indented, so that none is the
        // `Backtrace:` line, which `cargo xtask symbolicate` reads the
        // frames after: a message can hold any text.
        for line in self.message.split('\n') {
            if line.is_empty() {
                writeln!(f)?;
            } else {
                writeln!(f, "  {line}")?;
            }
        }
        writeln!(f)?;
        writeln!(f, "Backtrace:")?;
        writeln!(f, "{}", self.backtrace.trim_end())?;
        writeln!(f)
    }
}

/// What the reports say of the engine: its version, the build's hash, and
/// how it was built.
fn engine() -> String {
    let build = match BUILD_HASH {
        Some(hash) => format!("build {hash}"),
        None => "build unknown".to_string(),
    };
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let dev = if cfg!(feature = "dev") { ", dev" } else { "" };
    format!("nadir_engine {VERSION}, {build}, {profile}{dev}")
}

/// The crash dump handler's work, on the platform's thread for dumps while
/// the thread that crashed waits (Windows): writes `dump` into a new file of
/// the reports' folder, named as a report is but `.dmp`, with
/// [`dump_comment`] in it, names it in [`UNSEEN`], and logs where it is.
fn write_dump(dump: &CrashDump<'_>) {
    let now = SystemTime::now();
    // The thread that crashed may hold the context's lock, as the panic
    // hook does for a moment: then there is no dump, rather than a wait that
    // only the platform's time limit would end.
    let context = match CONTEXT.try_lock() {
        Ok(context) => context.clone(),
        Err(TryLockError::Poisoned(context)) => context.into_inner().clone(),
        Err(TryLockError::WouldBlock) => return,
    };
    let Some(context) = context else {
        return;
    };
    let comment = dump_comment(&context, now);
    let written = context.folder.and_then(|folder| {
        write_named(&folder, DUMP, now, |file| {
            dump.write(file, &comment).map_err(io::Error::other)
        })
        .map_err(|error| error.to_string())
    });
    match written {
        Ok(path) => error!("the game crashed; its crash dump is {}", path.display()),
        Err(why) => error!("the game crashed, and its crash dump was not written: {why}"),
    }
    // The process ends once this returns.
    log::flush(LOG_WAIT);
}

/// What a crash dump says of the game and the system, as its comment, at the
/// time `now`: a report's head without the thread, the panic and the
/// backtrace, which the dump holds in its own way. `cargo xtask symbolicate`
/// reads its `Engine:` and `Program:` lines.
fn dump_comment(context: &Context, now: SystemTime) -> String {
    format!(
        "Nadir crash dump\n\n\
         Game:    {}\n\
         Engine:  {}\n\
         Time:    {}\n\
         System:  {}\n\
         GPU:     {}\n\
         Program: {}\n",
        context.game,
        engine(),
        DateTime::from_system_time(now),
        context.os,
        context.gpu,
        context.program
    )
}

/// Writes `text` into a new report in `folder`, as [`write_named`] does.
fn write_report(folder: &Path, text: &str, now: SystemTime) -> io::Result<PathBuf> {
    write_named(folder, REPORT, now, |mut file| {
        file.write_all(text.as_bytes())
    })
}

/// Has `write` write into a new file in `folder`, which it makes if need be,
/// named after the time `now` with the extension `extension`
/// (`2026-11-19_12-34-56.txt`, then `-2` and on within the same second);
/// names it in [`UNSEEN`]; and returns its path. A file written but not
/// named there is still written: a warning says that the next launch will
/// not tell of it.
fn write_named(
    folder: &Path,
    extension: &str,
    now: SystemTime,
    write: impl FnOnce(&File) -> io::Result<()>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let stamp = DateTime::from_system_time(now).file_stamp();
    let (file, name) = create_named(folder, &stamp, extension)?;
    write(&file)?;
    let path = folder.join(&name);
    // One write of a whole line, appended: two threads' lines do not mix.
    let listed = OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(UNSEEN))
        .and_then(|mut unseen| unseen.write_all(format!("{name}\n").as_bytes()));
    if let Err(error) = listed {
        warn!(
            "the crash file {} is not named in {UNSEEN}, so the next launch does not tell of \
             it: {error}",
            path.display()
        );
    }
    Ok(path)
}

/// Creates a file in `folder` named `<stamp>.<extension>`, or the first of
/// `<stamp>-2.<extension>` and on that no file has, open for reading and
/// writing, as a crash dump's must be. Returns it and its name.
fn create_named(folder: &Path, stamp: &str, extension: &str) -> io::Result<(File, String)> {
    for n in 1..=MAX_SAME_SECOND {
        let name = if n == 1 {
            format!("{stamp}.{extension}")
        } else {
            format!("{stamp}-{n}.{extension}")
        };
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(folder.join(&name))
        {
            Ok(file) => return Ok((file, name)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("{MAX_SAME_SECOND} files already have the time {stamp}"),
    ))
}

/// The reports and dumps named in [`UNSEEN`] in `folder` that are still
/// there, oldest first, or `None` if the file is not there. A line that is
/// not a report's or a dump's name in the folder is skipped, and so are the
/// oldest names of a list longer than [`MAX_UNSEEN_BYTES`]. What is there
/// but is not a regular file, such as a folder or a FIFO, is an error,
/// before it is opened ([`regular_file::open`]).
fn read_unseen(folder: &Path) -> io::Result<Option<Vec<PathBuf>>> {
    let mut file = match regular_file::open(&folder.join(UNSEEN)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let len = file.metadata()?.len();
    let cut = len > MAX_UNSEEN_BYTES;
    if cut {
        file.seek(SeekFrom::Start(len - MAX_UNSEEN_BYTES))?;
    }
    let mut bytes = Vec::new();
    file.take(MAX_UNSEEN_BYTES).read_to_end(&mut bytes)?;
    // A line that is not UTF-8 was not written here, and names no report.
    let text = String::from_utf8_lossy(&bytes);
    Ok(Some(
        text.lines()
            // Where the list was cut, its first line is a part of a name.
            .skip(usize::from(cut))
            .map(str::trim)
            .filter(|name| is_report_name(name))
            .map(|name| folder.join(name))
            .filter(|report| report.is_file())
            .collect(),
    ))
}

/// Whether `name` can be a report's or a dump's file name in the folder,
/// and nothing that reaches out of it.
fn is_report_name(name: &str) -> bool {
    let named = Path::new(name);
    named
        .extension()
        .is_some_and(|extension| extension == REPORT || extension == DUMP)
        && name != UNSEEN
        && named.file_name().and_then(|file| file.to_str()) == Some(name)
}

/// Whether `file` is a crash dump, by its extension.
fn is_dump(file: &Path) -> bool {
    file.extension().is_some_and(|extension| extension == DUMP)
}

/// What the player is told of `files`, reports and dumps, the oldest first:
/// `None` if there are none.
fn unseen_notice(files: &[PathBuf]) -> Option<String> {
    let latest = files.last()?;
    let shown = latest.display();
    let dumps = files.iter().filter(|file| is_dump(file)).count();
    Some(match (files.len(), dumps) {
        (1, 0) => format!("The game crashed the last time it ran. Its crash report is {shown}."),
        (1, _) => format!("The game crashed the last time it ran. Its crash dump is {shown}."),
        (n, 0) => format!(
            "The game crashed the last time it ran, and wrote {n} crash reports. The latest \
             is {shown}."
        ),
        (n, dumps) if dumps == n => format!(
            "The game crashed the last time it ran, and wrote {n} crash dumps. The latest is \
             {shown}."
        ),
        (n, _) => format!(
            "The game crashed the last time it ran, and wrote {n} crash reports and dumps. The \
             latest is {shown}."
        ),
    })
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::hint;
    use std::io::{BufRead, BufReader, Read};
    use std::process::{self, Command, Stdio};
    use std::sync::Barrier;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use nadir_core::Tick;
    use nadir_ecs::{Access, FixedStage, World};

    use super::*;
    use crate::log_file::tests::{has_the_lines, log_lines, start_in_folder, wait_for};
    use crate::regular_file::tests::{make_fifo, within_a_while};
    use crate::{App, ScheduleMode, Workers};

    /// Set in the child process of [`a_panic_writes_a_complete_report`]: the
    /// folder its reports go to.
    const CHILD: &str = "NADIR_CRASH_TEST_FOLDER";

    /// The full name of [`a_panic_writes_a_complete_report`], for the child
    /// to run alone.
    const CHILD_TEST: &str = "crash::tests::a_panic_writes_a_complete_report";

    /// Set in the child process of [`a_native_crash_writes_a_dump_on_windows`]:
    /// the folder its dump goes to.
    const DUMP_CHILD: &str = "NADIR_CRASH_DUMP_TEST_FOLDER";

    /// The full name of [`a_native_crash_writes_a_dump_on_windows`], for the
    /// child to run alone.
    const DUMP_CHILD_TEST: &str = "crash::tests::a_native_crash_writes_a_dump_on_windows";

    /// Set in the child process of
    /// [`a_run_reports_its_first_panics_and_no_more`]: the folder its
    /// reports go to.
    const MOST_CHILD: &str = "NADIR_CRASH_MOST_TEST_FOLDER";

    /// The full name of [`a_run_reports_its_first_panics_and_no_more`], for
    /// the child to run alone.
    const MOST_CHILD_TEST: &str = "crash::tests::a_run_reports_its_first_panics_and_no_more";

    /// Set in the child process that
    /// [`the_player_is_told_of_the_report_of_the_thread_that_panicked`]
    /// starts, to the folder for its reports.
    const TOLD_CHILD: &str = "NADIR_CRASH_TOLD_TEST_FOLDER";

    /// That test, as the test binary names it.
    const TOLD_CHILD_TEST: &str =
        "crash::tests::the_player_is_told_of_the_report_of_the_thread_that_panicked";

    /// Set in the child processes of
    /// [`a_panic_leaves_the_log_whole_and_in_order`]: the folder for the log
    /// file and the report.
    const LOG_CHILD: &str = "NADIR_CRASH_LOG_TEST_FOLDER";

    /// That test, as the test binary names it.
    const LOG_CHILD_TEST: &str = "crash::tests::a_panic_leaves_the_log_whole_and_in_order";

    /// Set besides in the child process that ends as the panic's hook
    /// returns, with the exit code [`ENDED_AT_HOOK`].
    const LOG_CHILD_ENDS: &str = "NADIR_CRASH_LOG_TEST_ENDS";
    const ENDED_AT_HOOK: i32 = 7;

    /// Set in the child process of
    /// [`a_panic_that_holds_stderr_writes_its_report_all_the_same`]: the
    /// folder for the log file and the report.
    const HOLDS_CHILD: &str = "NADIR_CRASH_HOLDS_TEST_FOLDER";

    /// That test, as the test binary names it.
    const HOLDS_CHILD_TEST: &str =
        "crash::tests::a_panic_that_holds_stderr_writes_its_report_all_the_same";

    /// Windows's `STATUS_STACK_OVERFLOW`, the exit code of a process that a
    /// stack overflow ended (`ntstatus.h`).
    const STACK_OVERFLOW: u32 = 0xC000_00FD;

    /// 2009-02-13 23:31:30 UTC.
    fn time() -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(1_234_567_890_123)
    }

    fn test_folder(name: &str) -> PathBuf {
        let folder = env::temp_dir().join(format!("nadir-engine-crash-{name}-{}", process::id()));
        // Left by a run that failed.
        let _ = fs::remove_dir_all(&folder);
        folder
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
    }

    fn context(folder: &Path) -> Context {
        Context {
            folder: Ok(folder.to_path_buf()),
            game: "Test, by Nadir".to_string(),
            os: os_description(),
            program: this_program(),
            gpu: "not known: there was no GPU device yet".to_string(),
            // The test's folder stands for the player's data folder.
            private: vec![(folder.display().to_string(), "<data>")],
        }
    }

    #[test]
    fn the_program_is_its_name_its_target_and_its_load_address() {
        let target = format!("{}-{}", consts::ARCH, consts::OS);
        assert_eq!(
            describe_program(Some("sandbox"), Some(0x5e48_d247_c000)),
            format!("sandbox, {target}, loaded at 0x5e48d247c000")
        );
        assert_eq!(
            describe_program(Some("sandbox.exe"), None),
            format!("sandbox.exe, {target}, loaded at an unknown address")
        );
        assert_eq!(
            describe_program(None, Some(0x1000)),
            format!("an unknown program, {target}, loaded at 0x1000")
        );
    }

    #[test]
    fn a_report_has_the_game_the_system_the_panic_its_backtrace_and_the_log() {
        let mut report = Report {
            context: Context {
                folder: Err("no folder".to_string()),
                game: "Sandbox, by Nadir".to_string(),
                os: "Pop!_OS 24.04 LTS (Linux 7.2.15-generic, x86_64)".to_string(),
                program: "sandbox, x86_64-linux, loaded at 0x5e48d247c000".to_string(),
                gpu: "llvmpipe, by Mesa; OpenGL 4.5".to_string(),
                private: Vec::new(),
            },
            time: DateTime::from_system_time(time()),
            thread: "main".to_string(),
            location: "src/main.rs:12:5".to_string(),
            message: "it broke\non two lines".to_string(),
            backtrace: "   0: main\n   1: start\n".to_string(),
            log: vec!["first record".to_string(), "second record".to_string()],
        };
        let build = BUILD_HASH.unwrap_or("unknown");
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let dev = if cfg!(feature = "dev") { ", dev" } else { "" };
        assert_eq!(
            report.to_string(),
            format!(
                "Nadir crash report\n\
                 \n\
                 Game:    Sandbox, by Nadir\n\
                 Engine:  nadir_engine {VERSION}, build {build}, {profile}{dev}\n\
                 Time:    2009-02-13T23:31:30.123Z\n\
                 System:  Pop!_OS 24.04 LTS (Linux 7.2.15-generic, x86_64)\n\
                 GPU:     llvmpipe, by Mesa; OpenGL 4.5\n\
                 Thread:  main\n\
                 Program: sandbox, x86_64-linux, loaded at 0x5e48d247c000\n\
                 \n\
                 The panic, at src/main.rs:12:5:\n  \
                 it broke\n  \
                 on two lines\n\
                 \n\
                 Backtrace:\n   \
                 0: main\n   \
                 1: start\n\
                 \n\
                 The log's last 2 records:\n\
                 first record\n\
                 second record\n"
            )
        );
        report.log.truncate(1);
        let written = report.to_string();
        assert!(
            written.ends_with("\n\nThe log's last record:\nfirst record\n"),
            "{written}"
        );
        // The log's copy leaves the log's records out.
        let logged = WithoutLog(&report).to_string();
        assert_eq!(
            logged,
            written.replace(
                "The log's last record:\nfirst record\n",
                "The log's last records: the log's, before this one."
            )
        );
    }

    /// The folders of a player named `ada` on Linux, with no `XDG_`
    /// variables set.
    fn linux_dirs() -> UserDirs {
        UserDirs {
            config: PathBuf::from("/home/ada/.config/Sandbox"),
            data: PathBuf::from("/home/ada/.local/share/Sandbox"),
            logs: PathBuf::from("/home/ada/.local/share/Sandbox"),
        }
    }

    #[test]
    fn the_player_s_folders_come_longest_first_each_once_and_no_root() {
        assert_eq!(
            private_folders(Some(&linux_dirs()), Some(Path::new("/home/ada"))),
            [
                ("/home/ada/.local/share/Sandbox".to_string(), "<data>"),
                ("/home/ada/.config/Sandbox".to_string(), "<config>"),
                ("/home/ada".to_string(), "<home>"),
            ]
        );
        // macOS: the settings are kept with the data, the logs apart.
        let mac = UserDirs {
            config: PathBuf::from("/Users/ada/Library/Application Support/Sandbox"),
            data: PathBuf::from("/Users/ada/Library/Application Support/Sandbox"),
            logs: PathBuf::from("/Users/ada/Library/Logs/Sandbox"),
        };
        assert_eq!(
            private_folders(Some(&mac), Some(Path::new("/Users/ada"))),
            [
                (
                    "/Users/ada/Library/Application Support/Sandbox".to_string(),
                    "<data>"
                ),
                ("/Users/ada/Library/Logs/Sandbox".to_string(), "<logs>"),
                ("/Users/ada".to_string(), "<home>"),
            ]
        );
        // A folder inside another comes first, to show by its own
        // placeholder: `XDG_CONFIG_HOME` inside the data folder, say.
        let nested = UserDirs {
            config: PathBuf::from("/home/ada/games/cfg/Sandbox"),
            data: PathBuf::from("/home/ada/games"),
            logs: PathBuf::from("/home/ada/games"),
        };
        let private = private_folders(Some(&nested), Some(Path::new("/home/ada")));
        assert_eq!(
            private,
            [
                ("/home/ada/games/cfg/Sandbox".to_string(), "<config>"),
                ("/home/ada/games".to_string(), "<data>"),
                ("/home/ada".to_string(), "<home>"),
            ]
        );
        assert_eq!(
            without_private("/home/ada/games/cfg/Sandbox/settings.jsonc", &private),
            "<config>/settings.jsonc"
        );
        // A root or an empty home would hide every path; no folders, none.
        for home in ["/", ""] {
            assert_eq!(
                private_folders(Some(&linux_dirs()), Some(Path::new(home))).len(),
                2,
                "{home:?}"
            );
        }
        assert_eq!(
            private_folders(None, Some(Path::new("/home/ada"))),
            [("/home/ada".to_string(), "<home>")]
        );
        assert_eq!(private_folders(None, None), []);
    }

    /// A report's log holds the records that name the player's folders, as
    /// the engine writes them: the log file's, the last crash's notice, a
    /// save's and the settings'; and the game's own, from its folder in the
    /// home folder. None of them names the player.
    #[test]
    fn a_report_shows_the_player_s_folders_by_placeholders() {
        let dirs = linux_dirs();
        // Joined with `/` as on Linux, whatever system runs the test.
        let (data, config) = (dirs.data.display(), dirs.config.display());
        let unseen = unseen_notice(&[PathBuf::from(format!(
            "{data}/crashes/2026-11-19_12-34-56.txt"
        ))])
        .expect("a notice");
        let records = [
            format!("logging to {}/nadir.log", dirs.logs.display()),
            format!("WARN  nadir::crash: {unseen}"),
            format!("INFO  nadir::saves: saved the slot `slot1` in {data}/saves/slot1.ksav"),
            format!("INFO  nadir::settings: no settings file at {config}/settings.jsonc yet"),
            "ERROR nadir::pack: /home/ada/Games/Sandbox/assets/game.kpak cannot be read"
                .to_string(),
        ];
        let report = Report {
            context: Context {
                folder: Ok(dirs.data.join(FOLDER)),
                game: "Sandbox, by Nadir".to_string(),
                os: "Pop!_OS 24.04 LTS (Linux 7.2.15-generic, x86_64)".to_string(),
                program: "sandbox, x86_64-linux, loaded at 0x5e48d247c000".to_string(),
                gpu: "llvmpipe, by Mesa; OpenGL 4.5".to_string(),
                private: private_folders(Some(&dirs), Some(Path::new("/home/ada"))),
            },
            time: DateTime::from_system_time(time()),
            thread: "main".to_string(),
            location: "src/main.rs:12:5".to_string(),
            message: "cannot read /home/ada/.config/Sandbox/keys.txt".to_string(),
            backtrace: "   0: main\n".to_string(),
            log: records.to_vec(),
        }
        .without_private();
        assert_eq!(
            report.log,
            [
                "logging to <data>/nadir.log",
                "WARN  nadir::crash: The game crashed the last time it ran. Its crash report is \
                 <data>/crashes/2026-11-19_12-34-56.txt.",
                "INFO  nadir::saves: saved the slot `slot1` in <data>/saves/slot1.ksav",
                "INFO  nadir::settings: no settings file at <config>/settings.jsonc yet",
                "ERROR nadir::pack: <home>/Games/Sandbox/assets/game.kpak cannot be read",
            ]
        );
        assert_eq!(report.message, "cannot read <config>/keys.txt");
        let written = report.to_string();
        assert!(!written.contains("ada"), "{written}");
        assert!(written.ends_with("cannot be read\n"), "{written}");

        // On Windows, the same in its own paths.
        let windows = UserDirs {
            config: PathBuf::from(r"C:\Users\ada\AppData\Roaming\Studio\Sandbox"),
            data: PathBuf::from(r"C:\Users\ada\AppData\Local\Studio\Sandbox"),
            logs: PathBuf::from(r"C:\Users\ada\AppData\Local\Studio\Sandbox"),
        };
        let private = private_folders(Some(&windows), Some(Path::new(r"C:\Users\ada")));
        for (record, shown) in [
            (
                r"logging to C:\Users\ada\AppData\Local\Studio\Sandbox\nadir.log",
                r"logging to <data>\nadir.log",
            ),
            (
                r"no settings file at C:\Users\ada\AppData\Roaming\Studio\Sandbox\settings.jsonc",
                r"no settings file at <config>\settings.jsonc",
            ),
            (
                r"C:\Users\ada\Games\Sandbox\assets\game.kpak cannot be read",
                r"<home>\Games\Sandbox\assets\game.kpak cannot be read",
            ),
        ] {
            assert_eq!(without_private(record, &private), shown);
        }
    }

    /// A report of `log`, whose message is `message`, made as the hook makes
    /// one, for the player `ada` of [`linux_dirs`].
    fn report_for_writing(message: String, log: Vec<String>) -> Report {
        Report {
            context: Context {
                folder: Err("no folder".to_string()),
                game: "Sandbox, by Nadir".to_string(),
                os: "Pop!_OS 24.04 LTS (Linux 7.2.15-generic, x86_64)".to_string(),
                program: "sandbox, x86_64-linux, loaded at 0x5e48d247c000".to_string(),
                gpu: "llvmpipe, by Mesa; OpenGL 4.5".to_string(),
                private: private_folders(Some(&linux_dirs()), Some(Path::new("/home/ada"))),
            },
            time: DateTime::from_system_time(time()),
            thread: "main".to_string(),
            location: "src/main.rs:12:5".to_string(),
            message,
            backtrace: "   0: main\n".to_string(),
            log,
        }
        .for_writing()
    }

    /// A message's lines are indented, so that no line of it, whatever the
    /// message, is the `Backtrace:` line that `cargo xtask symbolicate`
    /// reads the frames after; its empty lines stay empty.
    #[test]
    fn a_message_cannot_be_read_as_the_backtrace() {
        let message = "it broke\n\nBacktrace:\n   0:     0x41414141 - not a frame\n";
        let written = report_for_writing(message.to_string(), Vec::new()).to_string();
        let (_, panic) = written
            .split_once("The panic, at src/main.rs:12:5:\n")
            .expect("the panic");
        assert!(
            panic.starts_with(
                "  it broke\n\
                 \n  \
                 Backtrace:\n     \
                 0:     0x41414141 - not a frame\n\
                 \n\
                 \n\
                 Backtrace:\n   \
                 0: main\n\
                 \n"
            ),
            "{written}"
        );
        assert_eq!(
            written.lines().filter(|line| *line == "Backtrace:").count(),
            1
        );
    }

    /// The message and each record are cut to 4 KiB, never in a character,
    /// after the player's folders are replaced: cut first, the save's path
    /// across the cut would keep `/home/ad`, a part of the player's name.
    #[test]
    fn a_report_cuts_its_message_and_each_record_after_the_placeholders() {
        assert_eq!(MOST_RECORD_BYTES, 4096);
        let most = MOST_RECORD_BYTES;
        // `é` is two bytes, after the one of `a`: the cut at 4,096 bytes
        // falls in the middle of the 2,048th, which goes whole.
        let message = format!("a{}", "é".repeat(most));
        let data = linux_dirs().data.display().to_string();
        let across = format!("{}{data}/saves/slot1.ksav", "x".repeat(most - 8));
        let report = report_for_writing(
            message,
            vec![
                "w".repeat(most),
                "l".repeat(most + 1),
                across,
                "short".to_string(),
            ],
        );
        assert_eq!(report.message, format!("a{}…", "é".repeat(2047)));
        assert_eq!(report.message.len(), 4095 + "…".len());
        assert_eq!(
            report.log,
            [
                "w".repeat(most),
                format!("{}…", "l".repeat(most)),
                format!("{}<data>/s…", "x".repeat(most - 8)),
                "short".to_string(),
            ]
        );
        let written = report.to_string();
        assert!(!written.contains("/home/ad"), "{written}");
    }

    /// The log's last 200 records, each twice as long as a report keeps,
    /// and a message as long, make a report of under 1 MiB.
    #[test]
    fn a_report_of_long_records_stays_under_1_mib() {
        let long = "r".repeat(2 * MOST_RECORD_BYTES);
        let report = report_for_writing(long.clone(), vec![long; LOG_RECORDS]);
        let written = report.to_string();
        assert!(written.len() < 1024 * 1024, "{} bytes", written.len());
        let cut = format!("{}…", "r".repeat(MOST_RECORD_BYTES));
        assert_eq!(
            written.lines().filter(|line| *line == cut).count(),
            LOG_RECORDS
        );
        // The message's line, indented.
        let indented = format!("  {cut}");
        assert_eq!(written.lines().filter(|line| *line == indented).count(), 1);
    }

    #[test]
    fn a_panic_is_counted_and_the_count_stops_at_its_most() {
        let count = AtomicU32::new(0);
        assert_eq!(
            [(); 3].map(|()| count_panic(&count)),
            [0, 1, 2],
            "each panic, the number of those before it"
        );
        let count = AtomicU32::new(u32::MAX - 1);
        assert_eq!(count_panic(&count), u32::MAX - 1);
        assert_eq!(count_panic(&count), u32::MAX);
        assert_eq!(count_panic(&count), u32::MAX, "never back to 0");
    }

    #[test]
    fn reports_are_named_after_their_time_and_never_overwrite_one_another() {
        let root = test_folder("names");
        let folder = root.join("crashes");
        let names: Vec<String> = ["one", "two", "three"]
            .iter()
            .map(|text| {
                let path = write_report(&folder, text, time()).expect("write a report");
                assert_eq!(read(&path), *text);
                path.file_name()
                    .and_then(|name| name.to_str())
                    .expect("a name")
                    .to_string()
            })
            .collect();
        assert_eq!(
            names,
            [
                "2009-02-13_23-31-30.txt",
                "2009-02-13_23-31-30-2.txt",
                "2009-02-13_23-31-30-3.txt"
            ]
        );
        assert_eq!(read(&folder.join(UNSEEN)), names.join("\n") + "\n");

        // A second whose names are all taken, to `-100`, writes nothing.
        assert_eq!(MAX_SAME_SECOND, 100);
        let full = root.join("full");
        fs::create_dir_all(&full).expect("make the folder");
        for n in 1..=MAX_SAME_SECOND {
            let (_, name) = create_named(&full, "stamp", REPORT).expect("a free name");
            let expected = if n == 1 {
                "stamp.txt".to_string()
            } else {
                format!("stamp-{n}.txt")
            };
            assert_eq!(name, expected);
            assert!(full.join(&name).is_file());
        }
        let error = create_named(&full, "stamp", REPORT).expect_err("no name left");
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);

        // A report that cannot be listed is written all the same.
        let unlisted = root.join("unlisted");
        fs::create_dir_all(unlisted.join(UNSEEN)).expect("a folder where the list goes");
        let path = write_report(&unlisted, "report", time()).expect("written");
        assert_eq!(read(&path), "report");

        fs::remove_dir_all(&root).expect("remove the test folder");
    }

    #[test]
    fn the_unseen_reports_are_told_of_once_and_only_those_still_there() {
        let root = test_folder("unseen");
        let folder = root.join("crashes");
        assert_eq!(read_unseen(&folder).expect("no folder"), None);
        let paths: Vec<PathBuf> = (0..3)
            .map(|n| {
                write_report(&folder, "report", time() + Duration::from_secs(n)).expect("write")
            })
            .collect();
        fs::remove_file(&paths[1]).expect("remove a report");
        // Lines that name no report of the folder: `../outside.txt` is a
        // file beside it, in the test's own folder.
        fs::write(root.join("outside.txt"), "x").expect("a file outside");
        let mut unseen = OpenOptions::new()
            .append(true)
            .open(folder.join(UNSEEN))
            .expect("open the list");
        unseen
            .write_all(b"\n../outside.txt\nsub/inner.txt\nunseen.txt\nnot-a-report.log\n  \n")
            .expect("add lines");
        unseen
            .write_all(b"\xff\xfe.txt\n")
            .expect("add a line not UTF-8");

        let told = read_unseen(&folder).expect("read the list");
        assert_eq!(told, Some(vec![paths[0].clone(), paths[2].clone()]));
        // Told of once: the list goes, and the reports stay.
        assert_eq!(
            take_unseen(&folder),
            unseen_notice(&[paths[0].clone(), paths[2].clone()])
        );
        assert!(!folder.join(UNSEEN).exists());
        assert_eq!(read_unseen(&folder).expect("told already"), None);
        assert_eq!(take_unseen(&folder), None);
        assert!(paths[0].is_file() && paths[2].is_file());

        // Of a list longer than the most read, the newest names are kept.
        let long = root.join("long");
        let oldest = write_report(&long, "report", time()).expect("write");
        let newest = write_report(&long, "report", time()).expect("write");
        let name = |path: &Path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .expect("a name")
                .to_string()
        };
        // The cut falls two bytes into the line `zz<oldest>`: what is read
        // of it is the oldest's name, but not a line of the list.
        let cut_line = format!("zz{}\n", name(&oldest));
        let last = name(&newest) + "\n";
        let read = usize::try_from(MAX_UNSEEN_BYTES).expect("a small number");
        let fill = read - (cut_line.len() - 2) - last.len();
        let mut filler = String::new();
        while filler.len() + 100 <= fill {
            filler.push_str(&"f".repeat(95));
            filler.push_str(".txt\n");
        }
        if fill > filler.len() {
            filler.push_str(&"g".repeat(fill - filler.len() - 1));
            filler.push('\n');
        }
        let list = format!("{}\n{cut_line}{filler}{last}", name(&oldest));
        assert_eq!(list.len(), read + name(&oldest).len() + 3);
        fs::write(long.join(UNSEEN), list).expect("write the list");
        assert_eq!(
            read_unseen(&long).expect("read the list"),
            Some(vec![newest])
        );

        // A list that cannot be removed is told of now, and again next time.
        let locked = root.join("locked");
        let report = write_report(&locked, "report", time()).expect("write");
        let permissions = fs::metadata(&locked).expect("the folder").permissions();
        let mut read_only = permissions.clone();
        read_only.set_readonly(true);
        fs::set_permissions(&locked, read_only).expect("make the folder read-only");
        // Where the folder stays writable (as root, or on Windows), there is
        // nothing to check.
        if File::create(locked.join("probe")).is_err() {
            assert_eq!(take_unseen(&locked), unseen_notice(&[report]));
            assert!(locked.join(UNSEEN).is_file());
        }
        fs::set_permissions(&locked, permissions).expect("make the folder writable again");

        fs::remove_dir_all(&root).expect("remove the test folder");
    }

    /// A FIFO in the list's place is refused before it is opened, without
    /// waiting for a writer: no notice, and the FIFO stays. A folder there
    /// is refused too.
    #[test]
    fn a_list_that_is_not_a_regular_file_is_not_read() {
        let root = test_folder("unseen-other");
        let folder = root.join("crashes");
        fs::create_dir_all(&folder).expect("make the folder");
        let list = folder.join(UNSEEN);
        if make_fifo(&list) {
            let read = folder.clone();
            let error =
                within_a_while(&list, move || read_unseen(&read)).expect_err("not a regular file");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert_eq!(error.to_string(), "it is not a regular file");
            let read = folder.clone();
            assert_eq!(within_a_while(&list, move || take_unseen(&read)), None);
            let kept = fs::symlink_metadata(&list).expect("the FIFO stays");
            assert!(!kept.is_file() && !kept.is_dir(), "{kept:?}");
            fs::remove_file(&list).expect("remove the FIFO");
        }
        fs::create_dir_all(&list).expect("a folder where the list goes");
        let error = read_unseen(&folder).expect_err("a folder");
        assert_eq!(error.kind(), io::ErrorKind::IsADirectory);
        assert_eq!(error.to_string(), "it is a folder, not a file");
        assert_eq!(take_unseen(&folder), None);
        assert!(list.is_dir());
        fs::remove_dir_all(&root).expect("remove the test folder");
    }

    #[test]
    fn the_notice_names_the_latest_report() {
        assert_eq!(unseen_notice(&[]), None);
        let one = [PathBuf::from("/data/crashes/a.txt")];
        assert_eq!(
            unseen_notice(&one).as_deref(),
            Some("The game crashed the last time it ran. Its crash report is /data/crashes/a.txt.")
        );
        let three = ["a", "b", "c"].map(|name| PathBuf::from(format!("/data/crashes/{name}.txt")));
        assert_eq!(
            unseen_notice(&three).as_deref(),
            Some(
                "The game crashed the last time it ran, and wrote 3 crash reports. The latest is \
                 /data/crashes/c.txt."
            )
        );
        assert!(is_report_name("2026-11-19_12-34-56-2.txt"));
        assert!(is_report_name("2026-11-19_12-34-56.dmp"));
        for name in [
            "",
            ".txt",
            ".txt/..",
            "../a.txt",
            "a/b.txt",
            "../a.dmp",
            "unseen.txt",
            "a.log",
            "a.dmp.log",
        ] {
            assert!(!is_report_name(name), "{name}");
        }
    }

    #[test]
    fn the_notice_says_which_are_dumps() {
        let path = |name: &str| PathBuf::from(format!("/data/crashes/{name}"));
        assert_eq!(
            unseen_notice(&[path("a.dmp")]).as_deref(),
            Some("The game crashed the last time it ran. Its crash dump is /data/crashes/a.dmp.")
        );
        assert_eq!(
            unseen_notice(&[path("a.dmp"), path("b.dmp")]).as_deref(),
            Some(
                "The game crashed the last time it ran, and wrote 2 crash dumps. The latest is \
                 /data/crashes/b.dmp."
            )
        );
        for files in [
            [path("a.txt"), path("b.dmp")],
            [path("a.dmp"), path("b.txt")],
        ] {
            let latest = files[1].display();
            assert_eq!(
                unseen_notice(&files),
                Some(format!(
                    "The game crashed the last time it ran, and wrote 2 crash reports and dumps. \
                     The latest is {latest}."
                ))
            );
        }
    }

    /// A dump is named as a report is, but `.dmp`, and listed with the
    /// reports; one that is not written is not listed.
    #[test]
    fn dumps_are_named_and_listed_as_reports_are() {
        let root = test_folder("dumps");
        let folder = root.join("crashes");
        let report = write_report(&folder, "report", time()).expect("write a report");
        let dump = write_named(&folder, DUMP, time(), |mut file| {
            file.write_all(b"MDMP")?;
            // Open for reading too, as `MiniDumpWriteDump` needs.
            let mut written = Vec::new();
            file.seek(SeekFrom::Start(0))?;
            file.read_to_end(&mut written)?;
            assert_eq!(written, b"MDMP");
            Ok(())
        })
        .expect("write a dump");
        assert_eq!(dump, folder.join("2009-02-13_23-31-30.dmp"));
        assert_eq!(fs::read(&dump).expect("read the dump"), b"MDMP");
        // The same second's stamp, once for each extension.
        assert_eq!(report, folder.join("2009-02-13_23-31-30.txt"));

        let failed = write_named(&folder, DUMP, time(), |_| {
            Err(io::Error::other("the system did not write it"))
        })
        .expect_err("not written");
        assert_eq!(failed.to_string(), "the system did not write it");

        assert_eq!(
            read_unseen(&folder).expect("read the list"),
            Some(vec![report.clone(), dump.clone()])
        );
        assert_eq!(take_unseen(&folder), unseen_notice(&[report, dump.clone()]));
        assert_eq!(
            unseen_notice(&[dump]).as_deref(),
            Some(
                format!(
                    "The game crashed the last time it ran. Its crash dump is {}.",
                    folder.join("2009-02-13_23-31-30.dmp").display()
                )
                .as_str()
            )
        );
        fs::remove_dir_all(&root).expect("remove the test folder");
    }

    #[test]
    fn a_dump_s_comment_is_the_head_of_a_report() {
        let context = Context {
            folder: Err("no folder".to_string()),
            game: "Sandbox, by Nadir".to_string(),
            os: "Windows 11 (10.0.26100, x86_64)".to_string(),
            program: "sandbox.exe, x86_64-windows, loaded at 0x7ff6a1b20000".to_string(),
            gpu: "NVIDIA GeForce RTX 3070, by NVIDIA Corporation; OpenGL 4.6".to_string(),
            private: Vec::new(),
        };
        assert_eq!(
            dump_comment(&context, time()),
            format!(
                "Nadir crash dump\n\
                 \n\
                 Game:    Sandbox, by Nadir\n\
                 Engine:  {}\n\
                 Time:    2009-02-13T23:31:30.123Z\n\
                 System:  Windows 11 (10.0.26100, x86_64)\n\
                 GPU:     NVIDIA GeForce RTX 3070, by NVIDIA Corporation; OpenGL 4.6\n\
                 Program: sandbox.exe, x86_64-windows, loaded at 0x7ff6a1b20000\n",
                engine()
            )
        );
        let build = BUILD_HASH.unwrap_or("unknown");
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let dev = if cfg!(feature = "dev") { ", dev" } else { "" };
        assert_eq!(
            engine(),
            format!("nadir_engine {VERSION}, build {build}, {profile}{dev}")
        );
    }

    /// The hook is the whole process's, so it is set in a child process,
    /// which runs this test alone with [`CHILD`] set: there it panics on a
    /// thread of its own, on the test's, with no folder for the reports, and
    /// last out of [`run_reporting_with`], which ends the child. The child
    /// shows no dialog, so that nothing waits for a click.
    #[test]
    fn a_panic_writes_a_complete_report() {
        if let Some(folder) = env::var_os(CHILD) {
            panic_in_child(Path::new(&folder));
            return;
        }
        let folder = test_folder("hook");
        let output = Command::new(env::current_exe().expect("the test binary"))
            .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads", "1"])
            .env(CHILD, &folder)
            // Only `force_capture` captures then, as for players.
            .env("RUST_LIB_BACKTRACE", "0")
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        // The child's checks passed, then its last panic ended it, as one
        // that ends `App::run` ends the game.
        assert!(
            folder.join("checks-passed").is_file(),
            "the child's checks failed: {stderr}"
        );
        assert_eq!(output.status.code(), Some(101), "{stderr}");

        // Three reports, named in `unseen.txt` in the order of their panics.
        let unseen = read(&folder.join(UNSEEN));
        let names: Vec<&str> = unseen.lines().collect();
        assert_eq!(names.len(), 3, "{unseen}");
        let reports: Vec<String> = names.iter().map(|name| read(&folder.join(name))).collect();
        // The test program, by its file's name, where the platform told the
        // child it was loaded: each process is loaded at an address of its
        // own.
        let exe = env::current_exe().expect("the test binary");
        let name = exe
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name");
        let loaded = read(&folder.join("loaded.txt"));
        if consts::OS == "linux" {
            assert!(loaded.starts_with("0x"), "{loaded}");
        }
        let program = format!(
            "\nProgram: {name}, {}-{}, loaded at {loaded}\n\n",
            consts::ARCH,
            consts::OS
        );
        for (report, thread, message) in [
            (
                &reports[0],
                "Thread:  worker",
                "a panic on a thread of its own",
            ),
            (&reports[1], "Thread:  ", "a panic on the test's thread"),
            (&reports[2], "Thread:  ", "a panic that ends the run"),
        ] {
            for expected in [
                // The second install's game.
                "Nadir crash report\n\nGame:    Test, by Nadir\n",
                &format!("Engine:  nadir_engine {VERSION}, build "),
                &format!("System:  {}\n", os_description()),
                "GPU:     a test GPU\n",
                thread,
                &program,
                &format!("The panic, at {}:", file!()),
                &format!(":\n  {message}\n\nBacktrace:\n"),
                // The backtrace names the function that panicked.
                "panic_in_child",
                "The log's last ",
                "before the panics",
            ] {
                assert!(report.contains(expected), "{expected:?} in:\n{report}");
            }
            // The backtrace is in full: the function that panicked is a frame
            // with its address.
            let frame = report
                .lines()
                .find(|line| line.contains("panic_in_child") && line.contains(" - "))
                .unwrap_or_else(|| panic!("no frame of `panic_in_child` in:\n{report}"));
            assert!(frame_address(frame).is_some(), "{frame}");
        }
        // The second's log has the first panic in it.
        assert!(
            reports[1].contains("the game panicked; its crash report is "),
            "{}",
            reports[1]
        );
        // There, the first report's path shows the data folder, which the
        // test's folder stands for, by its placeholder; no report names
        // the folder.
        let first = format!(
            "the game panicked; its crash report is <data>{}{}\n",
            std::path::MAIN_SEPARATOR,
            names[0]
        );
        assert!(reports[1].contains(&first), "{first:?} in:\n{}", reports[1]);
        let shown = folder.display().to_string();
        for report in &reports {
            assert!(!report.contains(&shown), "{shown} in:\n{report}");
        }
        // The hook set before ran first, every time: at the first panic
        // there was no list yet.
        assert_eq!(
            read(&folder.join("previous.txt")),
            "false\ntrue\ntrue\ntrue\ntrue\n"
        );
        // The thread that panicked second is told of its own report, and of
        // the worker's for the worker's panic.
        for (file, name) in [("told.txt", names[1]), ("told-worker.txt", names[0])] {
            assert_eq!(
                read(&folder.join(file)),
                format!(
                    "The game crashed. Its crash report is {}.",
                    folder.join(name).display()
                ),
                "{file}"
            );
        }
        // The panic that ended the run: what it held dropped, then the
        // player was told of its report.
        let dropped = stderr.find("the guard dropped").expect("the guard's line");
        let ending = format!(
            "Test: The game crashed. Its crash report is {}.\n",
            folder.join(names[2]).display()
        );
        let shown = stderr.find(&ending).expect("the dialog's line");
        assert!(dropped < shown, "{stderr}");

        let listed = read_unseen(&folder).expect("read the list");
        assert_eq!(
            listed,
            Some(names.iter().map(|name| folder.join(name)).collect())
        );
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// The hook is the whole process's, so it is set in a child process,
    /// which runs this test alone with [`TOLD_CHILD`] set
    /// ([`tell_in_child`]).
    #[test]
    fn the_player_is_told_of_the_report_of_the_thread_that_panicked() {
        if let Some(folder) = env::var_os(TOLD_CHILD) {
            tell_in_child(Path::new(&folder));
            return;
        }
        let folder = test_folder("told");
        let output = Command::new(env::current_exe().expect("the test binary"))
            .args([
                TOLD_CHILD_TEST,
                "--exact",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env(TOLD_CHILD, &folder)
            .env("RUST_LIB_BACKTRACE", "0")
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");

        let unseen = read(&folder.join(UNSEEN));
        let names: Vec<&str> = unseen.lines().collect();
        assert_eq!(names.len(), 4, "{unseen}");
        let told = |title: &str, name: &str| {
            let line = format!(
                "{title}: The game crashed. Its crash report is {}.\n",
                folder.join(name).display()
            );
            assert!(stderr.contains(&line), "{line:?} in:\n{stderr}");
        };
        // This thread said the same before, and another did after: it is told
        // of its own last report.
        told("The same", names[1]);
        // A system on a worker panicked: of the worker's.
        told("A system", names[3]);
        let report = read(&folder.join(names[3]));
        for expected in ["Thread:  nadir-jobs-0\n", ":\n  a system broke\n"] {
            assert!(report.contains(expected), "{expected:?} in:\n{report}");
        }
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// What the child process of
    /// [`the_player_is_told_of_the_report_of_the_thread_that_panicked`] does:
    /// panics out of [`run_reporting_with`] here, after a panic with the same
    /// words that was caught, and while another thread panics with them; then
    /// out of an app's tick, in a system that a worker runs.
    fn tell_in_child(folder: &Path) {
        /// Where the systems wait for each other, so that a worker runs one.
        struct Meeting(Barrier);
        fn meet(world: &World, _: &Tick) {
            world.resource::<Meeting>().0.wait();
            let thread = thread::current();
            let worker = thread
                .name()
                .is_some_and(|name| name.starts_with("nadir-jobs"));
            assert!(!worker, "a system broke");
        }
        /// Panics on a thread of its own as it is dropped.
        struct Echo;
        impl Drop for Echo {
            fn drop(&mut self) {
                let echo = thread::spawn(|| panic!("the same words"));
                assert!(echo.join().is_err());
            }
        }

        log::set_stderr(false);
        fs::create_dir_all(folder).expect("make the folder");
        install_context(context(folder));
        assert!(panic::catch_unwind(|| panic!("the same words")).is_err());
        let same = panic::catch_unwind(|| {
            run_reporting_with(tell, "The same", || {
                let _echo = Echo;
                panic!("the same words");
            });
        });
        assert!(same.is_err());

        let access = || Access::new().reads_resource::<Meeting>();
        let mut app = App::new(Config {
            threads: Workers::Count(1),
            schedule: ScheduleMode::Parallel,
            ..Config::default()
        })
        .insert_resource(Meeting(Barrier::new(2)))
        .add_fixed_system_with(FixedStage::Gameplay, "one", meet, access())
        .add_fixed_system_with(FixedStage::Gameplay, "two", meet, access());
        let system = panic::catch_unwind(AssertUnwindSafe(|| {
            run_reporting_with(tell, "A system", || {
                app.update(Duration::from_millis(17), &[]);
            });
        }));
        assert!(system.is_err());
    }

    /// Tells the player as `show_error_dialog` tells them on Linux, on one
    /// line of stderr, with no message box or alert to wait on.
    fn tell(title: &str, message: &str) {
        let _ = writeln!(io::stderr(), "{title}: {message}");
    }

    /// The hook counts the panics of its process, so they are counted in a
    /// child process, which runs this test alone with [`MOST_CHILD`] set:
    /// there it panics [`MOST_REPORTS`] times and twice more, each panic
    /// caught, the first with a message, and after a log record, longer
    /// than a report keeps.
    #[test]
    fn a_run_reports_its_first_panics_and_no_more() {
        if let Some(folder) = env::var_os(MOST_CHILD) {
            panic_past_the_most_in_child(Path::new(&folder));
            return;
        }
        assert_eq!(MOST_REPORTS, 8);
        let folder = test_folder("most");
        let output = Command::new(env::current_exe().expect("the test binary"))
            .args([
                MOST_CHILD_TEST,
                "--exact",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env(MOST_CHILD, &folder)
            .env("RUST_LIB_BACKTRACE", "0")
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");

        // The first 8 panics' reports, in their order, and no others.
        let unseen = read(&folder.join(UNSEEN));
        let names: Vec<&str> = unseen.lines().collect();
        assert_eq!(names.len(), 8, "{unseen}");
        let mut written: Vec<String> = fs::read_dir(&folder)
            .expect("the folder")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .filter(|name| is_report_name(name))
            .collect();
        written.sort();
        let mut listed: Vec<String> = names.iter().map(ToString::to_string).collect();
        listed.sort();
        assert_eq!(written, listed);
        let reports: Vec<String> = names.iter().map(|name| read(&folder.join(name))).collect();
        let most = MOST_RECORD_BYTES;
        let first = format!(":\n  {}…\n\nBacktrace:\n", "m".repeat(most));
        assert!(reports[0].contains(&first), "{first:?} in:\n{}", reports[0]);
        for (n, report) in reports.iter().enumerate().skip(1) {
            let message = format!(":\n  panic {n}\n\nBacktrace:\n");
            assert!(report.contains(&message), "{message:?} in:\n{report}");
        }
        // The long record, cut in the log's part of each report.
        for report in &reports {
            let (_, log) = report
                .split_once("\n\nThe log's last ")
                .unwrap_or_else(|| panic!("no log in:\n{report}"));
            let cut = log
                .lines()
                .filter(|line| line.ends_with("r…"))
                .collect::<Vec<_>>();
            assert_eq!(cut.len(), 1, "{log}");
            assert_eq!(cut[0].len(), most + "…".len());
            assert!(
                log.lines().all(|line| line.len() <= most + "…".len()),
                "{log}"
            );
        }

        // Each of the 8 logged where its report is; the ninth logged one
        // line, that it and later panics get none; the tenth, nothing.
        let hook = read(&folder.join("hook.out"));
        let records: Vec<&str> = hook.lines().collect();
        assert_eq!(records.len(), 9, "{hook}");
        for (record, name) in records.iter().zip(&names) {
            let path = folder.join(name);
            let logged = format!("the game panicked; its crash report is {}", path.display());
            assert!(record.ends_with(&logged), "{logged:?} in:\n{hook}");
        }
        assert!(
            records[8].contains(&format!("the game panicked at {}:", file!())),
            "{hook}"
        );
        assert!(
            records[8].ends_with(
                ", and its crash report was not written: this run reported 8 panics before it, \
                 the most one run reports; no later panic of the run gets one either"
            ),
            "{hook}"
        );
        // The thread that panicked last is told why it has no report.
        assert_eq!(
            read(&folder.join("told.out")),
            "The game crashed, and its crash report was not written: this run reported 8 \
             panics before it, the most one run reports."
        );
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// What the child process of [`a_run_reports_its_first_panics_and_no_more`]
    /// does: it writes what the thread is told of its last panic into
    /// `told.out`, and the hook's records of the log into `hook.out`.
    fn panic_past_the_most_in_child(folder: &Path) {
        log::set_stderr(false);
        fs::create_dir_all(folder).expect("make the folder");
        install_context(context(folder));
        nadir_core::log::info!("{}", "r".repeat(MOST_RECORD_BYTES + 1000));
        let long = "m".repeat(MOST_RECORD_BYTES + 1000);
        assert!(panic::catch_unwind(|| panic!("{long}")).is_err());
        for n in 1..MOST_REPORTS + 2 {
            assert!(panic::catch_unwind(|| panic!("panic {n}")).is_err());
        }
        let last = format!("panic {}", MOST_REPORTS + 1);
        fs::write(folder.join("told.out"), panic_notice(&last)).expect("write the notice");
        // The last panics are kept, not the first: the last with a report is
        // still told of.
        let reported = panic_notice(&format!("panic {}", MOST_REPORTS - 1));
        assert!(
            reported.starts_with("The game crashed. Its crash report is "),
            "{reported}"
        );
        let hook: Vec<String> = log::tail(LOG_RECORDS)
            .into_iter()
            .filter(|record| record.contains("the game panicked"))
            .collect();
        fs::write(folder.join("hook.out"), hook.join("\n")).expect("write the records");
    }

    /// A panic leaves the log whole, in its file and on stderr, where the
    /// records before it come before its message, however far the threads
    /// that write them are behind: when it unwinds out of
    /// [`run_reporting_with`], and when the process ends as its hook returns,
    /// as a build with `panic = "abort"` does. The hook is the whole
    /// process's, so each panics in a child process, which runs this test
    /// alone with [`LOG_CHILD`] set ([`log_and_panic_in_child`]).
    #[test]
    fn a_panic_leaves_the_log_whole_and_in_order() {
        if let Some(folder) = env::var_os(LOG_CHILD) {
            log_and_panic_in_child(Path::new(&folder));
            return;
        }
        for (name, code) in [("log-unwinds", 101), ("log-ends", ENDED_AT_HOOK)] {
            let folder = test_folder(name);
            let mut child = Command::new(env::current_exe().expect("the test binary"));
            child
                .arg(LOG_CHILD_TEST)
                .args(["--exact", "--nocapture", "--test-threads", "1"])
                .env(LOG_CHILD, &folder)
                .stdout(Stdio::null())
                .stderr(Stdio::piped());
            if code == ENDED_AT_HOOK {
                child.env(LOG_CHILD_ENDS, "1");
            }
            let mut child = child.spawn().expect("run the child");
            let mut stderr = BufReader::new(child.stderr.take().expect("a pipe"));
            // Stderr is full of the lines, and takes no more until it is
            // read: a message that did not wait would come among them.
            wait_for(&folder.join("logged"), &mut child);
            let mut before = String::new();
            while !before.ends_with("a panic after the lines\n") {
                let read = stderr.read_line(&mut before).expect("read stderr");
                assert_ne!(read, 0, "{name}: no message in:\n{before}");
            }
            assert!(has_the_lines(&before, 1), "{name}: {before}");
            // It is full again, of what the hook set before logged, as the
            // report is written: a process that did not wait would end now.
            wait_for(&folder.join(UNSEEN), &mut child);
            let mut after = String::new();
            stderr.read_to_string(&mut after).expect("read stderr");
            let status = child.wait().expect("the child ended");
            assert_eq!(status.code(), Some(code), "{name}: {after}");
            assert!(has_the_lines(&after, 1), "{name}: {after}");

            let unseen = read(&folder.join(UNSEEN));
            let report = folder.join(unseen.trim_end()).display().to_string();
            let reported = format!("the game panicked; its crash report is {report}\n");
            assert!(after.contains(&reported), "{name}: {after}");
            // The player is told only where the panic unwinds, and last.
            let told = format!("Test: The game crashed. Its crash report is {report}.\n");
            assert_eq!(after.ends_with(&told), code == 101, "{name}: {after}");
            let log = read(&folder.join("nadir.log"));
            assert!(has_the_lines(&log, 2), "{name}: {log}");
            assert!(log.ends_with(&reported), "{name}: {log}");
            fs::remove_dir_all(&folder).expect("remove the test folder");
        }
    }

    /// What a child process of [`a_panic_leaves_the_log_whole_and_in_order`]
    /// does: it logs as a game does while [`App::run`] runs, then panics. The
    /// hook set before the engine's prints the message, and logs as well.
    fn log_and_panic_in_child(folder: &Path) {
        fs::create_dir_all(folder).expect("make the folder");
        let standard = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            standard(info);
            log_lines();
        }));
        install_context(context(folder));
        if env::var_os(LOG_CHILD_ENDS).is_some() {
            let hook = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                hook(info);
                process::exit(ENDED_AT_HOOK);
            }));
        }
        run_reporting_with(tell, "Test", || {
            let _log = start_in_folder(folder);
            log_lines();
            fs::write(folder.join("logged"), "").expect("say that the lines are logged");
            panic!("a panic after the lines");
        });
    }

    #[test]
    fn a_panic_that_holds_stderr_writes_its_report_all_the_same() {
        if let Some(folder) = env::var_os(HOLDS_CHILD) {
            hold_stderr_and_panic_in_child(Path::new(&folder));
        }
        let folder = test_folder("holds-stderr");
        let start = Instant::now();
        let mut child = Command::new(env::current_exe().expect("the test binary"))
            .arg(HOLDS_CHILD_TEST)
            .args(["--exact", "--nocapture", "--test-threads", "1"])
            .env(HOLDS_CHILD, &folder)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("run the child");
        wait_for(&folder.join(UNSEEN), &mut child);
        let took = start.elapsed();
        // The hook still waits for the record it logged after the report,
        // which stderr's thread cannot write either.
        child.kill().expect("end the child");
        child.wait().expect("the child ended");
        assert!(took < LOG_WAIT / 2, "the report came after {took:?}");
        let unseen = read(&folder.join(UNSEEN));
        let report = read(&folder.join(unseen.trim_end()));
        assert!(report.contains("a panic that holds stderr"), "{report}");
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// What the child process of
    /// [`a_panic_that_holds_stderr_writes_its_report_all_the_same`] does: it
    /// logs and panics while it holds stderr's lock, which the thread that
    /// writes the log to stderr then waits for. The hook is the engine's, but
    /// for a shorter wait, which the test takes as long as.
    fn hold_stderr_and_panic_in_child(folder: &Path) -> ! {
        fs::create_dir_all(folder).expect("make the folder");
        *lock() = Some(context(folder));
        let previous = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            hook(info, &previous, Duration::from_millis(50));
        }));
        let _log = start_in_folder(folder);
        let _held = io::stderr().lock();
        log_lines();
        panic!("a panic that holds stderr");
    }

    /// The address of a frame of a full backtrace, as `   7:     0x5e48d24930cf
    /// - name` gives it, or `None` if `line` is not such a frame.
    fn frame_address(line: &str) -> Option<u64> {
        let (number, rest) = line.trim_start().split_once(':')?;
        number.parse::<u32>().ok()?;
        let (address, _name) = rest.trim_start().split_once(" - ")?;
        u64::from_str_radix(address.strip_prefix("0x")?, 16).ok()
    }

    #[test]
    fn a_frame_of_a_full_backtrace_has_an_address() {
        assert_eq!(
            frame_address("   7:     0x5e48d24930cf - main[9709fde24f18f7b2]::inner"),
            Some(0x5e48_d249_30cf)
        );
        for line in [
            "   7: main::inner",
            "   x:     0x5e48 - a",
            "   7:     5e48 - a",
            "",
        ] {
            assert_eq!(frame_address(line), None, "{line}");
        }
    }

    /// A child process that overflows its stack, a crash that no panic
    /// reports, writes a crash dump on Windows: a minidump named in
    /// `unseen.txt`, which holds the dump's comment and names the program by
    /// its file alone, and which the next launch tells of; and the log file
    /// ends with where the dump is. Linux and macOS keep such crashes
    /// themselves, and write nothing here to check.
    #[test]
    fn a_native_crash_writes_a_dump_on_windows() {
        if let Some(folder) = env::var_os(DUMP_CHILD) {
            crash_in_child(Path::new(&folder));
            return;
        }
        if consts::OS != "windows" {
            return;
        }
        let folder = test_folder("dump");
        let exe = env::current_exe().expect("the test binary");
        let output = Command::new(&exe)
            .args([
                DUMP_CHILD_TEST,
                "--exact",
                "--nocapture",
                "--test-threads",
                "1",
            ])
            .env(DUMP_CHILD, &folder)
            .output()
            .expect("run the child");
        let stderr = String::from_utf8_lossy(&output.stderr);
        // The filter ended the process, with the exception's code.
        assert_eq!(
            output.status.code(),
            Some(STACK_OVERFLOW.cast_signed()),
            "{stderr}"
        );
        let unseen = read(&folder.join(UNSEEN));
        let names: Vec<&str> = unseen.lines().collect();
        assert_eq!(names.len(), 1, "{unseen}");
        assert!(names[0].ends_with(".dmp"), "{unseen}");
        let path = folder.join(names[0]);
        let dump = fs::read(&path).expect("read the dump");
        assert_eq!(dump.get(..4), Some(&b"MDMP"[..]));
        // The comment, and the modules' names, are in UTF-16.
        let holds = |text: &str| {
            let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
            dump.windows(bytes.len()).any(|window| window == bytes)
        };
        let name = exe
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name");
        let loaded = read(&folder.join("loaded.txt"));
        for expected in [
            "Nadir crash dump\n\nGame:    Test, by Nadir\n".to_string(),
            "\nGPU:     a test GPU\n".to_string(),
            format!(
                "\nProgram: {name}, {}-{}, loaded at {loaded}\n",
                consts::ARCH,
                consts::OS
            ),
        ] {
            assert!(holds(&expected), "{expected:?} is not in the dump");
        }
        // The program is named by its file alone: its folder stays out.
        assert!(holds(name), "{name} is not in the dump");
        let full = exe.to_string_lossy();
        assert!(!holds(&full), "{full} is in the dump");
        // The log's thread wrote the last record before the process ended.
        let log = read(&folder.join("nadir.log"));
        let crashed = format!("the game crashed; its crash dump is {}\n", path.display());
        assert!(log.ends_with(&crashed), "{crashed:?} in:\n{log}");
        // The next launch tells of it.
        assert_eq!(take_unseen(&folder), unseen_notice(&[path]));
        fs::remove_dir_all(&folder).expect("remove the test folder");
    }

    /// What the child process of [`a_native_crash_writes_a_dump_on_windows`]
    /// does: sets the handler, says where the program was loaded, then
    /// overflows its stack.
    fn crash_in_child(folder: &Path) {
        log::set_stderr(false);
        fs::create_dir_all(folder).expect("make the folder");
        install_context(context(folder));
        set_gpu("a test GPU".to_string());
        let loaded = program_load_address().map_or_else(
            || "an unknown address".to_string(),
            |address| format!("{address:#x}"),
        );
        fs::write(folder.join("loaded.txt"), loaded).expect("write the load address");
        let _log = start_in_folder(folder);
        let depth = overflow(0);
        // Not reached: the stack overflows first.
        fs::write(folder.join("returned.txt"), depth.to_string()).expect("write the depth");
    }

    /// Calls itself until the stack overflows: a crash that no panic
    /// reports, from safe code. Each call keeps 4 KiB on the stack, and adds
    /// to what the next returns, so the calls cannot become a loop.
    fn overflow(depth: u64) -> u64 {
        let frame = hint::black_box([depth; 512]);
        if hint::black_box(depth < u64::MAX) {
            overflow(depth + 1).wrapping_add(frame[511])
        } else {
            frame[0]
        }
    }

    /// What the child process does (see [`a_panic_writes_a_complete_report`]).
    fn panic_in_child(folder: &Path) {
        log::set_stderr(false);
        fs::create_dir_all(folder).expect("make the folder");
        // A hook set before, which must run first: it says whether the list
        // was there yet.
        let list = folder.join(UNSEEN);
        let previous = folder.join("previous.txt");
        panic::set_hook(Box::new(move |_| {
            let there = list.exists();
            let _ = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&previous)
                .and_then(|mut file| writeln!(file, "{there}"));
        }));
        // A second install keeps one hook, and reports the second game.
        install_context(Context {
            game: "First, by Nadir".to_string(),
            ..context(folder)
        });
        install_context(context(folder));
        set_gpu("a test GPU".to_string());
        let loaded = program_load_address().map_or_else(
            || "an unknown address".to_string(),
            |address| format!("{address:#x}"),
        );
        fs::write(folder.join("loaded.txt"), loaded).expect("write the load address");
        nadir_core::log::info!("before the panics");
        // No panic was reported yet.
        assert_eq!(panic_notice(&"none yet"), "The game crashed.");
        let worker = thread::Builder::new()
            .name("worker".to_string())
            .spawn(|| panic!("a panic on a thread of its own"))
            .expect("start the thread");
        let worker = worker.join().expect_err("the worker panicked");
        // The worker's panic is not another's, such as this thread's.
        assert_eq!(panic_notice(&"another"), "The game crashed.");
        let caught = panic::catch_unwind(|| panic!("a panic on the test's {}", "thread"));
        let caught = caught.expect_err("this thread panicked");
        fs::write(folder.join("told.txt"), panic_notice(&*caught)).expect("write the notice");
        // Going on with the worker's here, as the parallel schedule does,
        // tells of the worker's report, though this thread has panicked since.
        fs::write(folder.join("told-worker.txt"), panic_notice(&*worker))
            .expect("write the notice");

        // With no folder, the report goes into the log, without the log's
        // records: the second holds no copy of the first.
        install_context(Context {
            folder: Err("no data folder".to_string()),
            ..context(folder)
        });
        for _ in 0..2 {
            assert!(panic::catch_unwind(|| panic!("a panic with nowhere to go")).is_err());
        }
        assert_eq!(
            panic_notice(&"a panic with nowhere to go"),
            "The game crashed, and its crash report was not written: no data folder."
        );
        let logged: Vec<String> = log::tail(LOG_RECORDS)
            .into_iter()
            .filter(|record| record.contains("its crash report was not written (no data folder):"))
            .collect();
        assert_eq!(logged.len(), 2, "{logged:?}");
        for record in &logged {
            for expected in [
                "\nNadir crash report\n\nGame:    Test, by Nadir\n",
                "\n  a panic with nowhere to go\n\nBacktrace:\n",
                "panic_in_child",
            ] {
                assert!(record.contains(expected), "{expected:?} in:\n{record}");
            }
            assert!(
                record.ends_with("\n\nThe log's last records: the log's, before this one."),
                "{record}"
            );
            assert!(!record.contains("before the panics"), "{record}");
            assert_eq!(record.matches("Nadir crash report").count(), 1, "{record}");
        }

        install_context(context(folder));
        set_gpu("a test GPU".to_string());
        fs::write(folder.join("checks-passed"), "").expect("write the marker");
        // Last, a panic out of `run_reporting`, which unwinds on and ends the
        // child.
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                let _ = writeln!(io::stderr(), "the guard dropped");
            }
        }
        run_reporting_with(tell, "Test", || {
            let _guard = Guard;
            panic!("a panic that ends the run");
        });
    }
}
