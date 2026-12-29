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

//! Logging: the [`error!`], [`warn!`], [`info!`], [`debug!`] and [`trace!`]
//! macros, a level filter, and three sinks.
//!
//! ```
//! use nadir_core::log::{self, Level, info, warn};
//!
//! log::set_stderr(false);
//! info!("loaded {} assets", 12);
//! warn!("texture missing");
//! log::set_target_level("nadir_render", Some(Level::Trace));
//! assert!(log::tail(1)[0].ends_with("texture missing"));
//! ```
//!
//! Every record that passes the filter goes to all active sinks:
//!
//! - **stderr**, on by default ([`set_stderr`]);
//! - a **file** with rotation, off until [`open_file`] is called;
//! - an in-memory **ring buffer** of the last [`RING_CAPACITY`] records,
//!   always on, read with [`tail`], or a record at a time with [`since`].
//!   The debug console and crash reports use it.
//!
//! A record's *target* is the module path of the code that logged it. The
//! filter has a default level ([`set_level`], initially [`Level::Info`]) and
//! optional per-target overrides ([`set_target_level`]).
//!
//! # Who writes
//!
//! By default a log call writes its record to stderr and to the file itself,
//! and returns once the system has it. That takes microseconds, but it can
//! take seconds where another program keeps the disk busy. A program that
//! must not wait, such as a game while it draws, starts a [`Writer`]: while
//! it lives, threads write the records, and a log call only hands them over.
//! [`flush`] waits for what they have not written yet.
//!
//! There is one logger per process. It can be used from any thread, but it
//! takes a lock, and it writes where no [`Writer`] does, so do not log from
//! the audio callback.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::OsString;
use std::fmt::{self, Write as _};
use std::fs::{self, File, OpenOptions};
use std::io::{self, IsTerminal, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::civil::DateTime;

use queue::Queue;

mod queue;

/// How many records the in-memory ring buffer keeps.
pub const RING_CAPACITY: usize = 1000;

/// The severity of a log record. Lower is more severe: `Error < Trace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Something failed and the result is wrong or missing.
    Error = 1,
    /// Something unexpected happened, but the engine carried on.
    Warn,
    /// A normal, notable event: startup, a level load.
    Info,
    /// Detail that helps when debugging.
    Debug,
    /// Very fine detail, possibly several records per frame.
    Trace,
}

impl Level {
    /// Returns the upper-case name used in log lines, such as `"WARN"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
            Self::Trace => "TRACE",
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(self.as_str())
    }
}

/// How the file sink rotates. See [`open_file`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileConfig {
    /// Rotate before a record would grow the file beyond this many bytes.
    /// A single record larger than this still gets written, alone in its
    /// file.
    pub max_bytes: u64,
    /// How many rotated files to keep besides the current one.
    pub keep: u32,
    /// Whether opening rotates an existing, non-empty file first, so that
    /// every run starts a fresh file. If `false`, opening appends.
    pub rotate_on_open: bool,
}

impl Default for FileConfig {
    /// 4 MiB per file, 3 rotated files, appending on open.
    fn default() -> Self {
        Self {
            max_bytes: 4 * 1024 * 1024,
            keep: 3,
            rotate_on_open: false,
        }
    }
}

/// Logs at [`Level::Error`], with `format!` syntax.
#[doc(hidden)]
#[macro_export]
macro_rules! __log_error {
    ($($arg:tt)+) => {
        $crate::log::__log($crate::log::Level::Error, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

/// Logs at [`Level::Warn`], with `format!` syntax.
#[doc(hidden)]
#[macro_export]
macro_rules! __log_warn {
    ($($arg:tt)+) => {
        $crate::log::__log($crate::log::Level::Warn, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

/// Logs at [`Level::Info`], with `format!` syntax.
#[doc(hidden)]
#[macro_export]
macro_rules! __log_info {
    ($($arg:tt)+) => {
        $crate::log::__log($crate::log::Level::Info, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

/// Logs at [`Level::Debug`], with `format!` syntax.
#[doc(hidden)]
#[macro_export]
macro_rules! __log_debug {
    ($($arg:tt)+) => {
        $crate::log::__log($crate::log::Level::Debug, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

/// Logs at [`Level::Trace`], with `format!` syntax.
#[doc(hidden)]
#[macro_export]
macro_rules! __log_trace {
    ($($arg:tt)+) => {
        $crate::log::__log($crate::log::Level::Trace, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

// The macros are exported from the crate root under hidden names, because
// that is the only place `macro_rules!` can export from, and re-exported
// here under their real ones.
#[doc(inline)]
pub use crate::{
    __log_debug as debug, __log_error as error, __log_info as info, __log_trace as trace,
    __log_warn as warn,
};

/// Sets the level for every target that has no override of its own.
/// Records less severe than this are dropped.
pub fn set_level(level: Level) {
    let mut logger = logger();
    logger.filter.default = level;
    publish_most_verbose(&logger.filter);
}

/// Sets, or with `None` removes, the level override for `target` and the
/// modules inside it.
///
/// `target` is a module path such as `nadir_render` or
/// `nadir_render::batch`. When several overrides match a record, the
/// longest wins.
pub fn set_target_level(target: &str, level: Option<Level>) {
    let mut logger = logger();
    logger.filter.set_target(target, level);
    publish_most_verbose(&logger.filter);
}

/// Returns `true` if a record at `level` from `target` would be logged.
///
/// The macros check this themselves. Call it only to skip expensive work
/// that exists purely to build a log message.
pub fn enabled(level: Level, target: &str) -> bool {
    // Most disabled records are rejected here, without taking the lock.
    level as u8 <= MOST_VERBOSE.load(Ordering::Relaxed)
        && level <= logger().filter.level_for(target)
}

/// Turns the stderr sink on or off. It is on by default.
pub fn set_stderr(enabled: bool) {
    logger().stderr = enabled;
}

/// Starts writing records to the file at `path`, replacing any file sink
/// already open. The parent directory must exist.
///
/// When the file is full (see [`FileConfig`]) it is renamed to `<path>.1`,
/// the previous `<path>.1` to `<path>.2` and so on, the oldest is deleted,
/// and a fresh file is started. If rotating fails, for example because
/// another program holds one of the files, logging continues in the current
/// file.
///
/// While a [`Writer`] lives, this waits until the records logged before it
/// are in the file they were meant for, however long the disk takes.
///
/// Returns an error if the file cannot be opened, in which case the
/// previous file sink (if any) stays in place.
pub fn open_file(path: impl AsRef<Path>, config: FileConfig) -> io::Result<()> {
    wait_for_file();
    let file = RotatingFile::open(path.as_ref(), config)?;
    *lock(&FILE) = Some(file);
    Ok(())
}

/// Stops writing records to a file. Does nothing if no file is open.
///
/// The file has every record logged before this call once it returns. While
/// a [`Writer`] lives, this waits for that, however long the disk takes.
pub fn close_file() {
    wait_for_file();
    *lock(&FILE) = None;
}

/// Waits until the records logged so far are in the file, if a thread writes
/// them.
fn wait_for_file() {
    let [file, _] = lock(&QUEUES).clone();
    if let Some(queue) = file {
        queue.wait_written(Duration::MAX);
    }
}

/// How long the last [`Writer`] waits, as it is dropped, for what its
/// threads have not written yet. A busy disk was seen to hold up one write
/// for 8.6 s (ADR-0140), so only what takes nothing at all, such as a pipe
/// that nobody reads, should reach this limit.
const LAST_WAIT: Duration = Duration::from_secs(30);

/// Threads that write the log while this lives, so that no log call waits
/// for a disk.
///
/// Without one, each log call writes its own record, and waits as long as
/// that takes: seconds, where another program keeps the disk busy. While one
/// lives, a log call hands its record over and returns:
///
/// - One thread writes the file, and another stderr, so that neither holds
///   up the other. Where stderr is a terminal, log calls still write it
///   themselves: a terminal is no disk, and its lines stay in order with
///   what else the program prints. Elsewhere, call [`flush`] before you
///   print to stderr something that must come after the log so far.
/// - Log calls still fill the ring buffer themselves: [`tail`] and [`since`]
///   miss nothing.
/// - Where a thread cannot keep up, up to 1 MiB of records waits, about
///   10,000 lines. The records after those are left out of what that thread
///   writes, and a line in their place says how many are missing.
///
/// Writers that overlap share the threads. Dropping the last one waits until
/// the threads have written what was logged, and then log calls write their
/// own records again. It waits for 30 s at most: a thread that takes longer
/// stays at work.
///
/// # What a crash can lose
///
/// A record is in the file a fraction of a millisecond after its log call,
/// or once a busy disk takes it. A process that ends before then, without
/// dropping the writer, loses it: one that is killed, or that crashes with
/// no panic. Call [`flush`] before [`std::process::exit`], and at the end of
/// a panic hook, after which a program built with `panic = "abort"` ends.
///
/// ```
/// use nadir_core::log::{self, FileConfig, info};
///
/// # fn main() -> std::io::Result<()> {
/// # log::set_stderr(false);
/// # let path = std::env::temp_dir().join(format!("nadir-core-doc-{}.log", std::process::id()));
/// log::open_file(&path, FileConfig::default())?;
/// let writer = log::Writer::start()?;
/// info!("written by a thread");
/// drop(writer);
/// info!("written by this call");
///
/// let text = std::fs::read_to_string(&path)?;
/// assert_eq!(text.lines().count(), 2);
/// # log::close_file();
/// # std::fs::remove_file(&path)
/// # }
/// ```
#[derive(Debug)]
#[must_use = "the threads write the log only while the writer lives"]
pub struct Writer(());

impl Writer {
    /// Starts the threads, or shares those of a writer that lives.
    ///
    /// # Errors
    ///
    /// Fails if the system refuses a thread. Then log calls go on writing
    /// their own records.
    pub fn start() -> io::Result<Self> {
        let mut logger = logger();
        logger.add_writer(io::stderr().is_terminal())?;
        *lock(&QUEUES) = logger.queues();
        Ok(Self(()))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let mut logger = logger();
        logger.remove_writer(LAST_WAIT);
        *lock(&QUEUES) = logger.queues();
    }
}

/// Waits until the records logged before this call are written, for `limit`
/// at most, and returns whether they are. Without a [`Writer`], each log
/// call has written its record already.
///
/// Written means that the system has them: they outlive the process, but not
/// a power cut in the seconds before the system puts them on the disk.
///
/// It never waits for a log call, so a panic hook can call it, wherever the
/// panic was. A thread that holds stderr's lock ([`std::io::Stderr::lock`])
/// can wait for the whole `limit`: the thread that writes stderr needs that
/// lock.
///
/// ```
/// use std::time::Duration;
///
/// use nadir_core::log::{self, info};
///
/// # fn main() -> std::io::Result<()> {
/// # log::set_stderr(false);
/// let _writer = log::Writer::start()?;
/// info!("the last words");
/// // Before `std::process::exit`, which drops nothing.
/// assert!(log::flush(Duration::from_secs(5)));
/// # Ok(())
/// # }
/// ```
pub fn flush(limit: Duration) -> bool {
    let queues = lock(&QUEUES).clone();
    wait_written(queues, limit)
}

/// Waits until the threads have written what each of the `queues` holds, for
/// `limit` at most, and returns whether they have.
fn wait_written(queues: [Option<Arc<Queue>>; 2], limit: Duration) -> bool {
    let start = Instant::now();
    let mut written = true;
    for queue in queues.into_iter().flatten() {
        written &= queue.wait_written(limit.saturating_sub(start.elapsed()));
    }
    written
}

/// Returns up to `max_records` of the most recent records, oldest first,
/// formatted as they appear in the log file.
pub fn tail(max_records: usize) -> Vec<String> {
    logger().ring.tail(max_records)
}

/// Calls `each` with each record logged after the process's first `cursor`
/// records that the ring buffer still holds, oldest first, formatted as
/// [`tail`] gives them; and returns how many records the process has logged
/// so far, the cursor for the next call. A cursor of 0 reads all the ring
/// holds; records that left the ring before they were read are skipped. It
/// allocates nothing, so a reader can call it every frame.
///
/// `each` runs with the logger's lock held, so it must not log, call another
/// function of this module, or start or drop a [`Writer`]: that deadlocks or
/// panics, except in [`flush`].
///
/// ```
/// use nadir_core::log::{self, warn};
///
/// log::set_stderr(false);
/// // Nothing read: only the count so far, from which to read on.
/// let cursor = log::since(u64::MAX, |_| {});
/// warn!("texture missing");
/// let mut read = Vec::new();
/// let next = log::since(cursor, |record| read.push(record.to_string()));
/// assert!(read.iter().any(|record| record.ends_with("texture missing")));
/// assert!(next > cursor);
/// ```
pub fn since(cursor: u64, each: impl FnMut(&str)) -> u64 {
    logger().ring.since(cursor, each)
}

/// The entry point behind the logging macros.
#[doc(hidden)]
pub fn __log(level: Level, target: &str, args: fmt::Arguments<'_>) {
    thread_local! {
        /// Reused buffer for the formatted message.
        static MESSAGE: RefCell<String> = const { RefCell::new(String::new()) };
    }

    if !enabled(level, target) {
        return;
    }
    let time = SystemTime::now();
    if let Some(literal) = args.as_str() {
        logger().write(time, level, target, literal);
        return;
    }
    // Format before taking the lock. Formatting runs arbitrary `Display`
    // code, and if that code logs, it must not find the lock held.
    let formatted = MESSAGE.try_with(|buffer| {
        let Ok(mut buffer) = buffer.try_borrow_mut() else {
            return false;
        };
        buffer.clear();
        // Writing to a `String` only fails if a `Display` impl reports an
        // error; whatever was formatted up to that point is still logged.
        let _ = buffer.write_fmt(args);
        logger().write(time, level, target, &buffer);
        true
    });
    // The buffer is unavailable in two rare cases: this record is being
    // logged from inside another record's `Display` impl, or the thread is
    // shutting down. Fall back to a temporary string.
    if !matches!(formatted, Ok(true)) {
        let message = args.to_string();
        logger().write(time, level, target, &message);
    }
}

/// The most verbose level any target is set to, as a `Level as u8`.
static MOST_VERBOSE: AtomicU8 = AtomicU8::new(Level::Info as u8);

static LOGGER: Mutex<Logger> = Mutex::new(Logger::new());

/// The file that records go to, if one is open. It has a lock of its own, so
/// that the thread that writes it, which never takes the logger's, holds up
/// no log call. Whoever takes both takes the logger's first.
static FILE: Mutex<Option<RotatingFile>> = Mutex::new(None);

/// The logger's queues, the file's first, for those who wait for them. They
/// are here too because [`flush`] must not take the logger's lock: a panic
/// can come while its thread holds that, and the panic hook would wait
/// forever. This one is held only to read or set it, by whoever sets it
/// while they hold the logger's.
static QUEUES: Mutex<[Option<Arc<Queue>>; 2]> = Mutex::new([None, None]);

fn logger() -> MutexGuard<'static, Logger> {
    lock(&LOGGER)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while the lock was held (say, in the panic hook's own
    // logging) must not silence the log for good: the state behind the
    // lock is still usable.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn publish_most_verbose(filter: &Filter) {
    MOST_VERBOSE.store(filter.most_verbose() as u8, Ordering::Relaxed);
}

struct Logger {
    filter: Filter,
    stderr: bool,
    /// How many [`Writer`]s live.
    writers: usize,
    /// Where the file's records wait for the thread that writes them, while
    /// a [`Writer`] lives. Without it, a log call writes the file.
    file_queue: Option<Arc<Queue>>,
    /// The same for stderr, unless it is a terminal.
    stderr_queue: Option<Arc<Queue>>,
    ring: Ring,
    /// Reused buffer for the line being written.
    line: String,
}

impl Logger {
    const fn new() -> Self {
        Self {
            filter: Filter::new(),
            stderr: true,
            writers: 0,
            file_queue: None,
            stderr_queue: None,
            ring: Ring::new(),
            line: String::new(),
        }
    }

    fn write(&mut self, time: SystemTime, level: Level, target: &str, message: &str) {
        self.line.clear();
        format_line(&mut self.line, time, level, target, message);
        if self.stderr {
            match &self.stderr_queue {
                Some(queue) => queue.push(&self.line),
                None => write_stderr(&self.line),
            }
        }
        match &self.file_queue {
            Some(queue) => queue.push(&self.line),
            None => write_file(&self.line),
        }
        self.ring.push(self.line.trim_end_matches('\n'));
    }

    /// The file's queue and stderr's, as [`QUEUES`] has them.
    fn queues(&self) -> [Option<Arc<Queue>>; 2] {
        [self.file_queue.clone(), self.stderr_queue.clone()]
    }

    /// Has threads write the file and stderr, unless that is a `terminal`,
    /// for one more [`Writer`].
    fn add_writer(&mut self, terminal: bool) -> io::Result<()> {
        self.writers += 1;
        let started = self.start_threads(terminal);
        if started.is_err() {
            // One of the two may have started.
            self.remove_writer(Duration::ZERO);
        }
        started
    }

    /// Starts the threads that are not there yet. One that is belongs to
    /// another [`Writer`], or was stuck as the last one was dropped.
    fn start_threads(&mut self, terminal: bool) -> io::Result<()> {
        if self.file_queue.is_none() {
            self.file_queue = Some(Queue::start("nadir-log", write_file)?);
        }
        if self.stderr_queue.is_none() && !terminal {
            self.stderr_queue = Some(Queue::start("nadir-log-err", write_stderr)?);
        }
        Ok(())
    }

    /// After the last [`Writer`], waits until the threads have written what
    /// they were handed, for `limit` at most, and has log calls write their
    /// own records again. A thread that takes longer goes on, and gets the
    /// records after those too, so that they stay in order and no log call
    /// waits for what holds it up.
    ///
    /// The logger's lock is held throughout: no record comes between the
    /// last that a thread writes and the first that a log call does.
    fn remove_writer(&mut self, limit: Duration) {
        self.writers -= 1;
        if self.writers > 0 {
            return;
        }
        let start = Instant::now();
        for slot in [&mut self.file_queue, &mut self.stderr_queue] {
            let left = limit.saturating_sub(start.elapsed());
            if let Some(queue) = slot.take_if(|queue| queue.wait_written(left)) {
                queue.close();
            }
        }
    }
}

/// Writes a record into `line`, as every sink shows it.
fn format_line(line: &mut String, time: SystemTime, level: Level, target: &str, message: &str) {
    // Writing to a `String` cannot fail.
    let _ = writeln!(
        line,
        "{} {level:<5} {target}: {message}",
        DateTime::from_system_time(time)
    );
}

/// The record that a thread writes in place of `missing` others, which came
/// while [`queue::CAPACITY`] bytes of them already waited.
fn missing_line(missing: u64) -> String {
    let records = match missing {
        1 => "1 record is".to_string(),
        n => format!("{n} records are"),
    };
    let mut line = String::new();
    format_line(
        &mut line,
        SystemTime::now(),
        Level::Warn,
        module_path!(),
        &format!("{records} missing here: records came faster than they could be written"),
    );
    line
}

fn write_stderr(record: &str) {
    // If stderr is closed or full there is nowhere to report it.
    let _ = io::stderr().lock().write_all(record.as_bytes());
}

/// Writes `record` to the file, if one is open.
fn write_file(record: &str) {
    if let Some(file) = lock(&FILE).as_mut() {
        file.write_line(record);
    }
}

struct Filter {
    default: Level,
    /// Per-target overrides, in no particular order.
    targets: Vec<(String, Level)>,
}

impl Filter {
    const fn new() -> Self {
        Self {
            default: Level::Info,
            targets: Vec::new(),
        }
    }

    fn set_target(&mut self, target: &str, level: Option<Level>) {
        self.targets.retain(|(existing, _)| existing != target);
        if let Some(level) = level {
            self.targets.push((target.to_string(), level));
        }
    }

    fn level_for(&self, target: &str) -> Level {
        self.targets
            .iter()
            .filter(|(prefix, _)| is_inside(target, prefix))
            .max_by_key(|(prefix, _)| prefix.len())
            .map_or(self.default, |&(_, level)| level)
    }

    fn most_verbose(&self) -> Level {
        self.targets
            .iter()
            .map(|&(_, level)| level)
            .fold(self.default, Level::max)
    }
}

/// Returns `true` if `target` is the module `module` or is nested inside it.
fn is_inside(target: &str, module: &str) -> bool {
    target
        .strip_prefix(module)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

struct Ring {
    records: VecDeque<String>,
    /// How many records were ever pushed: the last of them are `records`.
    pushed: u64,
}

impl Ring {
    const fn new() -> Self {
        Self {
            records: VecDeque::new(),
            pushed: 0,
        }
    }

    fn push(&mut self, record: &str) {
        // Once full, recycle the oldest record's allocation.
        let mut slot = if self.records.len() >= RING_CAPACITY {
            self.records.pop_front().unwrap_or_default()
        } else {
            String::new()
        };
        slot.clear();
        slot.push_str(record);
        self.records.push_back(slot);
        self.pushed += 1;
    }

    fn tail(&self, max_records: usize) -> Vec<String> {
        let skip = self.records.len().saturating_sub(max_records);
        self.records.iter().skip(skip).cloned().collect()
    }

    /// Calls `each` with the records pushed after the first `cursor` that
    /// it still holds, and returns how many were pushed.
    fn since(&self, cursor: u64, mut each: impl FnMut(&str)) -> u64 {
        // The number of the oldest record held: the ring holds the last.
        let oldest = self.pushed - self.records.len() as u64;
        let skip = usize::try_from(cursor.saturating_sub(oldest)).unwrap_or(usize::MAX);
        for record in self.records.iter().skip(skip) {
            each(record);
        }
        self.pushed
    }
}

struct RotatingFile {
    path: PathBuf,
    config: FileConfig,
    file: File,
    /// Bytes in the current file.
    size: u64,
    /// Rotate before the file would grow past this size. It is
    /// `config.max_bytes`, pushed further out after a failed rotation.
    rotate_at: u64,
}

impl RotatingFile {
    fn open(path: &Path, config: FileConfig) -> io::Result<Self> {
        if config.rotate_on_open && fs::metadata(path).is_ok_and(|existing| existing.len() > 0) {
            shift_files(path, config.keep)?;
        }
        let (file, size) = open_for_append(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            config,
            file,
            size,
            rotate_at: config.max_bytes,
        })
    }

    /// Appends `line`, which ends with a newline, rotating first if needed.
    fn write_line(&mut self, line: &str) {
        let len = line.len() as u64;
        if self.size > 0 && self.size.saturating_add(len) > self.rotate_at && self.rotate().is_err()
        {
            // Keep logging to the current file, and do not retry on every
            // line: wait until another `max_bytes` have been written.
            self.rotate_at = self.size.saturating_add(self.config.max_bytes);
        }
        // A failed write (disk full, file removed) cannot be reported
        // through the log itself; the record still reaches the other sinks.
        if self.file.write_all(line.as_bytes()).is_ok() {
            self.size += len;
        }
    }

    fn rotate(&mut self) -> io::Result<()> {
        shift_files(&self.path, self.config.keep)?;
        let (file, size) = open_for_append(&self.path)?;
        // Assigning drops the old handle, which by now refers to the file
        // that was renamed to `<path>.1`.
        self.file = file;
        self.size = size;
        self.rotate_at = self.config.max_bytes;
        Ok(())
    }
}

fn open_for_append(path: &Path) -> io::Result<(File, u64)> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

/// Moves `path` out of the way: `path` becomes `path.1`, `path.1` becomes
/// `path.2`, and so on up to `path.<keep>`, whose old contents are lost.
/// With `keep == 0`, `path` is simply deleted.
fn shift_files(path: &Path, keep: u32) -> io::Result<()> {
    if keep == 0 {
        return ignore_not_found(fs::remove_file(path));
    }
    for index in (1..keep).rev() {
        ignore_not_found(fs::rename(numbered(path, index), numbered(path, index + 1)))?;
    }
    ignore_not_found(fs::rename(path, numbered(path, 1)))
}

/// Returns `path` with `.<index>` appended to the file name.
fn numbered(path: &Path, index: u32) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(format!(".{index}"));
    PathBuf::from(name)
}

fn ignore_not_found(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::queue::tests::{PATIENCE, Stuck};
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    // These tests use private `Logger`, `Filter` and `Ring` values, never
    // the process-wide logger: unit tests run in parallel and would step on
    // each other's settings. The process-wide logger and the file sink are
    // tested in `tests/log.rs`.

    fn quiet_logger() -> Logger {
        let mut logger = Logger::new();
        logger.stderr = false;
        logger
    }

    #[test]
    fn levels_order_from_most_to_least_severe() {
        assert!(Level::Error < Level::Warn);
        assert!(Level::Warn < Level::Info);
        assert!(Level::Info < Level::Debug);
        assert!(Level::Debug < Level::Trace);
    }

    #[test]
    fn level_names() {
        let names = [
            Level::Error,
            Level::Warn,
            Level::Info,
            Level::Debug,
            Level::Trace,
        ]
        .map(Level::as_str);
        assert_eq!(names, ["ERROR", "WARN", "INFO", "DEBUG", "TRACE"]);
        assert_eq!(Level::Warn.to_string(), "WARN");
        assert_eq!(format!("[{:<5}]", Level::Warn), "[WARN ]");
    }

    #[test]
    fn default_config_matches_the_documented_policy() {
        let config = FileConfig::default();
        assert_eq!(config.keep, 3);
        assert_eq!(config.max_bytes, 4 * 1024 * 1024);
        assert!(!config.rotate_on_open);
    }

    #[test]
    fn filter_defaults_to_info() {
        let filter = Filter::new();
        assert_eq!(filter.level_for("nadir_render"), Level::Info);
        assert_eq!(filter.most_verbose(), Level::Info);
    }

    #[test]
    fn target_overrides_apply_to_a_module_and_everything_inside_it() {
        let mut filter = Filter::new();
        filter.set_target("nadir_render", Some(Level::Trace));
        assert_eq!(filter.level_for("nadir_render"), Level::Trace);
        assert_eq!(filter.level_for("nadir_render::batch"), Level::Trace);
        assert_eq!(filter.level_for("nadir_render::batch::sort"), Level::Trace);
        // A name that merely starts with the same letters is another crate.
        assert_eq!(filter.level_for("nadir_renderer"), Level::Info);
        assert_eq!(filter.level_for("nadir_audio"), Level::Info);
        assert_eq!(filter.level_for("nadir"), Level::Info);
    }

    #[test]
    fn the_longest_matching_override_wins() {
        let mut filter = Filter::new();
        filter.set_target("nadir_render::batch", Some(Level::Error));
        filter.set_target("nadir_render", Some(Level::Debug));
        assert_eq!(filter.level_for("nadir_render::batch::sort"), Level::Error);
        assert_eq!(filter.level_for("nadir_render::camera"), Level::Debug);
        // An override can make a target quieter than the default as well.
        assert_eq!(filter.most_verbose(), Level::Debug);
    }

    #[test]
    fn overrides_can_be_replaced_and_removed() {
        let mut filter = Filter::new();
        filter.set_target("game", Some(Level::Trace));
        filter.set_target("game", Some(Level::Warn));
        assert_eq!(filter.targets.len(), 1);
        assert_eq!(filter.level_for("game::player"), Level::Warn);
        assert_eq!(filter.most_verbose(), Level::Info);

        filter.set_target("game", None);
        assert!(filter.targets.is_empty());
        assert_eq!(filter.level_for("game::player"), Level::Info);
        // Removing an override that does not exist is fine.
        filter.set_target("game", None);
    }

    #[test]
    fn most_verbose_follows_the_default_and_the_overrides() {
        let mut filter = Filter::new();
        filter.default = Level::Error;
        assert_eq!(filter.most_verbose(), Level::Error);
        filter.set_target("a", Some(Level::Debug));
        filter.set_target("b", Some(Level::Warn));
        assert_eq!(filter.most_verbose(), Level::Debug);
        filter.default = Level::Trace;
        assert_eq!(filter.most_verbose(), Level::Trace);
    }

    #[test]
    fn lines_have_a_timestamp_level_target_and_message() {
        let mut logger = quiet_logger();
        let time = UNIX_EPOCH + Duration::from_millis(1_234_567_890_123);
        logger.write(
            time,
            Level::Info,
            "nadir_assets::server",
            "loaded 12 assets",
        );
        logger.write(time, Level::Error, "game", "boom");
        assert_eq!(
            logger.ring.tail(10),
            [
                "2009-02-13T23:31:30.123Z INFO  nadir_assets::server: loaded 12 assets",
                "2009-02-13T23:31:30.123Z ERROR game: boom",
            ]
        );
    }

    #[test]
    fn multi_line_messages_stay_one_record() {
        let mut logger = quiet_logger();
        logger.write(UNIX_EPOCH, Level::Warn, "game", "first\nsecond\n");
        let records = logger.ring.tail(10);
        assert_eq!(
            records,
            ["1970-01-01T00:00:00.000Z WARN  game: first\nsecond"]
        );
    }

    /// The record `message` as [`write_message`] logs it.
    fn line_of(message: &str) -> String {
        format!("1970-01-01T00:00:00.000Z INFO  game: {message}\n")
    }

    fn write_message(logger: &mut Logger, message: &str) {
        logger.write(UNIX_EPOCH, Level::Info, "game", message);
    }

    #[test]
    fn a_log_call_returns_while_the_file_and_stderr_are_stuck() {
        let (file, mut stderr) = (Stuck::new(), Stuck::new());
        let mut logger = Logger::new();
        logger.file_queue = Some(Arc::clone(&file.queue));
        logger.stderr_queue = Some(Arc::clone(&stderr.queue));
        write_message(&mut logger, "one");
        assert_eq!(file.writing(), line_of("one"));
        assert_eq!(stderr.writing(), line_of("one"));
        // Both writes are stuck.
        logger.stderr = false;
        write_message(&mut logger, "two");
        logger.stderr = true;
        write_message(&mut logger, "three");
        assert_eq!(
            logger.ring.tail(3),
            ["one", "two", "three"].map(|message| line_of(message).trim_end().to_string())
        );
        // The file goes on by itself.
        file.go_on();
        assert_eq!(file.writing(), line_of("two"));
        file.go_on();
        assert_eq!(file.writing(), line_of("three"));
        // Stderr was off for the second.
        stderr.let_go();
        assert_eq!(stderr.writing(), line_of("three"));
    }

    #[test]
    fn waiting_takes_both_threads_and_ends_at_its_limit() {
        let (mut file, mut stderr) = (Stuck::new(), Stuck::new());
        let mut logger = Logger::new();
        assert!(wait_written(logger.queues(), Duration::ZERO));
        logger.file_queue = Some(Arc::clone(&file.queue));
        logger.stderr_queue = Some(Arc::clone(&stderr.queue));
        assert!(wait_written(logger.queues(), Duration::ZERO));
        write_message(&mut logger, "one");
        assert!(!wait_written(logger.queues(), Duration::from_millis(5)));
        file.let_go();
        assert!(file.queue.wait_written(PATIENCE));
        assert!(!wait_written(logger.queues(), Duration::from_millis(5)));
        stderr.let_go();
        assert!(wait_written(logger.queues(), PATIENCE));

        // The file's thread alone is stuck.
        let mut file = Stuck::new();
        logger.file_queue = Some(Arc::clone(&file.queue));
        write_message(&mut logger, "two");
        assert!(stderr.queue.wait_written(PATIENCE));
        assert!(!wait_written(logger.queues(), Duration::from_millis(5)));
        file.let_go();
        assert!(wait_written(logger.queues(), PATIENCE));
    }

    #[test]
    fn writers_share_their_threads_and_the_last_one_ends_them() {
        let mut logger = quiet_logger();
        logger.add_writer(false).expect("start the threads");
        let queues = |logger: &Logger| logger.queues().map(|queue| queue.as_ref().map(Arc::as_ptr));
        let started = queues(&logger);
        assert!(started.iter().all(Option::is_some));
        logger.add_writer(false).expect("share the threads");
        assert_eq!(queues(&logger), started);
        logger.remove_writer(PATIENCE);
        assert_eq!(queues(&logger), started);
        logger.remove_writer(PATIENCE);
        assert_eq!(queues(&logger), [None, None]);
        // And again, after the last.
        logger.add_writer(false).expect("start new threads");
        assert!(queues(&logger).iter().all(Option::is_some));
    }

    #[test]
    fn a_terminal_gets_no_thread() {
        let mut logger = quiet_logger();
        logger.add_writer(true).expect("start the thread");
        assert!(logger.file_queue.is_some());
        assert!(logger.stderr_queue.is_none());
    }

    #[test]
    fn a_thread_stuck_as_the_last_writer_goes_keeps_the_records_after_it_too() {
        let mut stuck = Stuck::new();
        let mut logger = quiet_logger();
        logger.file_queue = Some(Arc::clone(&stuck.queue));
        logger.add_writer(false).expect("start the other thread");
        write_message(&mut logger, "one");
        assert_eq!(stuck.writing(), line_of("one"));
        logger.remove_writer(Duration::from_millis(5));
        // The other thread had nothing left to write.
        assert!(logger.stderr_queue.is_none());
        write_message(&mut logger, "two");
        // The next writer takes it over, and ends it once it goes on.
        logger.add_writer(false).expect("start the other thread");
        assert!(logger.stderr_queue.is_some());
        write_message(&mut logger, "three");
        stuck.let_go();
        assert_eq!(stuck.writing(), line_of("two"));
        assert_eq!(stuck.writing(), line_of("three"));
        logger.remove_writer(PATIENCE);
        assert!(logger.file_queue.is_none());
        assert!(stuck.has_ended());
    }

    #[test]
    fn ring_keeps_only_the_most_recent_records() {
        let mut ring = Ring::new();
        assert!(ring.tail(5).is_empty());
        for n in 0..RING_CAPACITY + 250 {
            ring.push(&format!("record {n}"));
        }
        assert_eq!(ring.records.len(), RING_CAPACITY);
        let all = ring.tail(usize::MAX);
        assert_eq!(all.len(), RING_CAPACITY);
        assert_eq!(all[0], "record 250");
        assert_eq!(
            all[RING_CAPACITY - 1],
            format!("record {}", RING_CAPACITY + 249)
        );
        // Oldest first, and no more than asked for.
        assert_eq!(
            ring.tail(2),
            [
                format!("record {}", RING_CAPACITY + 248),
                format!("record {}", RING_CAPACITY + 249)
            ]
        );
        assert!(ring.tail(0).is_empty());
    }

    #[test]
    fn since_reads_each_record_once_from_its_cursor_and_skips_those_lost() {
        let mut ring = Ring::new();
        let read = |ring: &Ring, cursor: u64| {
            let mut records = Vec::new();
            let next = ring.since(cursor, |record| records.push(record.to_string()));
            (records, next)
        };
        assert_eq!(read(&ring, 0), (Vec::new(), 0));
        for n in 0..3 {
            ring.push(&format!("record {n}"));
        }
        assert_eq!(
            read(&ring, 0),
            (
                vec!["record 0".into(), "record 1".into(), "record 2".into()],
                3
            )
        );
        ring.push("record 3");
        assert_eq!(read(&ring, 3), (vec!["record 3".to_string()], 4));
        assert_eq!(read(&ring, 4), (Vec::new(), 4));
        // A cursor from past the end reads nothing, and gives the count.
        assert_eq!(read(&ring, u64::MAX), (Vec::new(), 4));
        // Records that left the ring before they were read are skipped.
        for n in 4..RING_CAPACITY + 10 {
            ring.push(&format!("record {n}"));
        }
        let (records, next) = read(&ring, 2);
        assert_eq!(next, RING_CAPACITY as u64 + 10);
        assert_eq!(records.len(), RING_CAPACITY);
        assert_eq!(records[0], "record 10");
        let (records, _) = read(&ring, next - 2);
        assert_eq!(
            records,
            [
                format!("record {}", RING_CAPACITY + 8),
                format!("record {}", RING_CAPACITY + 9)
            ]
        );
    }

    #[test]
    fn a_full_ring_recycles_allocations() {
        let mut ring = Ring::new();
        for _ in 0..RING_CAPACITY {
            ring.push("a record of typical length, give or take");
        }
        let oldest = ring.records[0].as_ptr();
        ring.push("short");
        assert_eq!(ring.records[RING_CAPACITY - 1], "short");
        assert_eq!(ring.records[RING_CAPACITY - 1].as_ptr(), oldest);
    }

    #[test]
    fn rotated_files_are_numbered_after_the_full_file_name() {
        assert_eq!(
            numbered(Path::new("logs/nadir.log"), 1),
            Path::new("logs/nadir.log.1")
        );
        assert_eq!(
            numbered(Path::new("nadir.log"), 12),
            Path::new("nadir.log.12")
        );
    }

    #[test]
    fn only_not_found_is_ignored() {
        assert!(ignore_not_found(Ok(())).is_ok());
        assert!(ignore_not_found(Err(io::ErrorKind::NotFound.into())).is_ok());
        let denied = ignore_not_found(Err(io::ErrorKind::PermissionDenied.into()));
        assert_eq!(
            denied.map_err(|error| error.kind()),
            Err(io::ErrorKind::PermissionDenied)
        );
    }
}
