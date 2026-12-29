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

//! Tests of the process-wide logger and its file sink, through the public
//! API only.
//!
//! Everything here shares one logger, so each test takes `LOGGER_LOCK` and
//! leaves the logger as it found it.

use std::env;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nadir_core::log::{self, FileConfig, Level, Writer, debug, error, info, trace, warn};

static LOGGER_LOCK: Mutex<()> = Mutex::new(());

/// How long a test waits for what should come at once.
const PATIENCE: Duration = Duration::from_secs(30);

/// Serializes the tests, silences stderr and restores the default filter.
/// A test that fails while holding the lock must not fail the others.
fn exclusive_logger() -> MutexGuard<'static, ()> {
    let guard = LOGGER_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    log::close_file();
    log::set_stderr(false);
    log::set_level(Level::Info);
    log::set_target_level(module_path!(), None);
    guard
}

/// Returns a fresh, empty directory for one test, under `target/tmp`.
fn scratch_dir(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("nadir-core-log")
        .join(test);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove the previous run's directory");
    }
    fs::create_dir_all(&dir).expect("create the test directory");
    dir
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()))
}

/// The message part of each line: everything after `<timestamp> <LEVEL> <target>: `.
fn messages(text: &str) -> Vec<&str> {
    text.lines()
        .map(|line| line.split_once(": ").expect("line has a target").1)
        .collect()
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("list the test directory")
        .map(|entry| {
            entry
                .expect("read a directory entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn records_reach_the_ring_buffer_with_level_and_target() {
    let _guard = exclusive_logger();
    error!("disk {} is on fire", 3);
    warn!("plain literal");
    let tail = log::tail(2);
    // The target is this file's module path: the test crate's name.
    assert!(
        tail[0].ends_with(" ERROR log: disk 3 is on fire"),
        "{tail:?}"
    );
    assert!(tail[1].ends_with(" WARN  log: plain literal"), "{tail:?}");
    // The line starts with an RFC 3339 UTC timestamp.
    let stamp = tail[0].split(' ').next().expect("line has a timestamp");
    assert_eq!(stamp.len(), "2026-10-12T19:28:03.123Z".len(), "{stamp}");
    assert!(
        stamp.ends_with('Z') && stamp.as_bytes()[10] == b'T',
        "{stamp}"
    );
}

#[test]
fn the_level_filter_drops_less_severe_records() {
    let _guard = exclusive_logger();
    let target = module_path!();

    // Default: Info and more severe.
    assert!(log::enabled(Level::Info, target));
    assert!(!log::enabled(Level::Debug, target));
    info!("marker one");
    debug!("dropped: debug at the default level");
    assert!(log::tail(1)[0].ends_with("marker one"));

    log::set_level(Level::Warn);
    assert!(!log::enabled(Level::Info, target));
    info!("dropped: info at warn level");
    warn!("marker two");
    assert!(log::tail(1)[0].ends_with("marker two"));

    // A per-target override beats the default, in either direction.
    log::set_target_level(target, Some(Level::Trace));
    assert!(log::enabled(Level::Trace, target));
    assert!(!log::enabled(Level::Info, "some_other_crate"));
    trace!("marker three");
    assert!(log::tail(1)[0].ends_with(" TRACE log: marker three"));

    log::set_target_level(target, None);
    assert!(!log::enabled(Level::Trace, target));
    trace!("dropped: trace after the override was removed");
    assert!(log::tail(1)[0].ends_with("marker three"));

    log::set_level(Level::Info);
}

#[test]
fn arguments_of_dropped_records_are_not_formatted() {
    struct Explosive;
    impl fmt::Display for Explosive {
        fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
            panic!("a dropped record was formatted");
        }
    }

    let _guard = exclusive_logger();
    trace!("{Explosive}");
}

#[test]
fn a_display_impl_that_logs_does_not_deadlock() {
    struct Chatty(u32);
    impl fmt::Display for Chatty {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            if self.0 > 0 {
                info!("inner {} sees {}", self.0, Chatty(self.0 - 1));
            }
            write!(f, "chatty-{}", self.0)
        }
    }

    let _guard = exclusive_logger();
    info!("outer sees {}", Chatty(2));
    let tail = log::tail(3);
    // Inner records are written first, because they are logged while the
    // outer message is still being formatted.
    assert!(tail[0].ends_with("inner 1 sees chatty-0"), "{tail:?}");
    assert!(tail[1].ends_with("inner 2 sees chatty-1"), "{tail:?}");
    assert!(tail[2].ends_with("outer sees chatty-2"), "{tail:?}");
}

#[test]
fn logging_works_from_several_threads() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("threads");
    let path = dir.join("nadir.log");
    log::open_file(&path, FileConfig::default()).expect("open the log file");
    std::thread::scope(|scope| {
        for thread in 0..4 {
            scope.spawn(move || {
                for n in 0..50 {
                    info!("thread {thread} record {n}");
                }
            });
        }
    });
    log::close_file();

    let text = read(&path);
    let mut seen = messages(&text);
    assert_eq!(seen.len(), 200, "every record is one intact line");
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 200, "no record is lost or duplicated");
}

#[test]
fn the_file_rotates_by_size_and_keeps_three_copies() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("rotate_by_size");
    let path = dir.join("nadir.log");
    let config = FileConfig {
        max_bytes: 400,
        keep: 3,
        rotate_on_open: false,
    };
    log::open_file(&path, config).expect("open the log file");
    for n in 0..100 {
        info!("record {n:03}");
    }
    log::close_file();

    // The current file plus exactly three rotated copies; older ones are gone.
    assert_eq!(
        file_names(&dir),
        ["nadir.log", "nadir.log.1", "nadir.log.2", "nadir.log.3"]
    );

    // No file exceeds the limit, and every rotated file is as full as it
    // can be: one more line would not have fit.
    let line_len = read(&path)
        .lines()
        .next()
        .expect("the current file has a line")
        .len() as u64
        + 1;
    for name in file_names(&dir) {
        let size = fs::metadata(dir.join(&name))
            .expect("stat a log file")
            .len();
        assert!(size <= config.max_bytes, "{name} is {size} bytes");
        if name != "nadir.log" {
            assert!(
                size + line_len > config.max_bytes,
                "{name} was rotated early, at {size} bytes"
            );
        }
    }

    // Oldest to newest, the files hold a gapless run of records that ends
    // with the last one written.
    let texts = ["nadir.log.3", "nadir.log.2", "nadir.log.1", "nadir.log"]
        .map(|name| read(&dir.join(name)));
    let kept: Vec<&str> = texts.iter().flat_map(|text| messages(text)).collect();
    let first: usize = kept[0]
        .strip_prefix("record ")
        .expect("record prefix")
        .parse()
        .expect("record number");
    assert!(
        first > 0,
        "with 100 records and 400-byte files, the oldest records must have been dropped"
    );
    let expected: Vec<String> = (first..100).map(|n| format!("record {n:03}")).collect();
    assert_eq!(kept, expected);
}

#[test]
fn opening_appends_by_default() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("append");
    let path = dir.join("nadir.log");
    fs::write(&path, "from an earlier run\n").expect("seed the log file");

    log::open_file(&path, FileConfig::default()).expect("open the log file");
    info!("from this run");
    log::close_file();

    let text = read(&path);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "from an earlier run");
    assert!(lines[1].ends_with("from this run"));
    assert_eq!(file_names(&dir), ["nadir.log"]);
}

#[test]
fn rotate_on_open_starts_every_run_with_a_fresh_file() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("rotate_on_open");
    let path = dir.join("nadir.log");
    let config = FileConfig {
        rotate_on_open: true,
        ..FileConfig::default()
    };

    // Five runs, one record each. An empty file is not worth rotating, so
    // the very first open creates no `.1`.
    for run in 0..5 {
        log::open_file(&path, config).expect("open the log file");
        info!("run {run}");
        log::close_file();
    }

    assert_eq!(
        file_names(&dir),
        ["nadir.log", "nadir.log.1", "nadir.log.2", "nadir.log.3"]
    );
    assert_eq!(messages(&read(&path)), ["run 4"]);
    assert_eq!(messages(&read(&dir.join("nadir.log.1"))), ["run 3"]);
    assert_eq!(messages(&read(&dir.join("nadir.log.2"))), ["run 2"]);
    assert_eq!(messages(&read(&dir.join("nadir.log.3"))), ["run 1"]);
}

#[test]
fn keeping_no_copies_truncates_instead_of_rotating() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("keep_zero");
    let path = dir.join("nadir.log");
    log::open_file(
        &path,
        FileConfig {
            max_bytes: 200,
            keep: 0,
            rotate_on_open: false,
        },
    )
    .expect("open the log file");
    for n in 0..20 {
        info!("record {n:03}");
    }
    log::close_file();

    assert_eq!(file_names(&dir), ["nadir.log"]);
    let text = read(&path);
    assert!(text.len() <= 200, "{} bytes", text.len());
    assert_eq!(messages(&text).last(), Some(&"record 019"));
}

#[test]
fn an_oversized_record_is_written_whole() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("oversized");
    let path = dir.join("nadir.log");
    log::open_file(
        &path,
        FileConfig {
            max_bytes: 100,
            keep: 3,
            rotate_on_open: false,
        },
    )
    .expect("open the log file");
    let long = "x".repeat(500);
    info!("{long}");
    info!("after");
    log::close_file();

    // The long record went into the empty first file without rotating, and
    // the next record rotated it out.
    assert_eq!(file_names(&dir), ["nadir.log", "nadir.log.1"]);
    assert_eq!(messages(&read(&dir.join("nadir.log.1"))), [long.as_str()]);
    assert_eq!(messages(&read(&path)), ["after"]);
}

#[test]
fn a_failed_rotation_keeps_logging_to_the_current_file() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("rotation_fails");
    let path = dir.join("nadir.log");
    // A non-empty directory where `nadir.log.1` should go makes the rename fail.
    fs::create_dir(dir.join("nadir.log.1")).expect("create the obstacle");
    fs::write(dir.join("nadir.log.1").join("occupied"), "x").expect("fill the obstacle");

    log::open_file(
        &path,
        FileConfig {
            max_bytes: 200,
            keep: 1,
            rotate_on_open: false,
        },
    )
    .expect("open the log file");
    for n in 0..20 {
        info!("record {n:03}");
    }
    log::close_file();

    // Nothing was lost: every record is in the one file that could be written.
    let text = read(&path);
    let expected: Vec<String> = (0..20).map(|n| format!("record {n:03}")).collect();
    assert_eq!(messages(&text), expected);
}

#[test]
fn opening_a_file_in_a_missing_directory_fails_and_keeps_the_old_sink() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("open_fails");
    let path = dir.join("nadir.log");
    log::open_file(&path, FileConfig::default()).expect("open the log file");

    let missing = dir.join("no").join("such").join("dir").join("nadir.log");
    assert!(log::open_file(&missing, FileConfig::default()).is_err());

    info!("still going to the first file");
    log::close_file();
    assert_eq!(messages(&read(&path)), ["still going to the first file"]);
}

/// Starts a [`Writer`], whose threads write the log.
fn writer() -> Writer {
    Writer::start().expect("start the log's threads")
}

/// `<what> 0` to `<what> <count - 1>`.
fn numbered(what: &str, count: usize) -> Vec<String> {
    (0..count).map(|n| format!("{what} {n}")).collect()
}

#[test]
fn a_writer_s_thread_writes_every_record_whole_and_each_thread_s_in_order() {
    let _guard = exclusive_logger();
    let path = scratch_dir("writer_threads").join("nadir.log");
    log::open_file(&path, FileConfig::default()).expect("open the log file");
    let writer = writer();
    thread::scope(|scope| {
        for thread in 0..4 {
            scope.spawn(move || {
                for n in 0..1000 {
                    info!("thread {thread} record {n}");
                }
            });
        }
    });
    // Waits until all of them are written.
    drop(writer);

    let text = read(&path);
    let seen = messages(&text);
    assert_eq!(seen.len(), 4000);
    for thread in 0..4 {
        let what = format!("thread {thread} record");
        let its: Vec<&str> = seen
            .iter()
            .copied()
            .filter(|message| message.starts_with(&what))
            .collect();
        assert_eq!(its, numbered(&what, 1000));
    }
    log::close_file();
}

#[test]
fn the_file_rotates_the_same_by_a_writer_s_thread_as_by_the_log_calls() {
    let _guard = exclusive_logger();
    let config = FileConfig {
        max_bytes: 400,
        keep: 3,
        rotate_on_open: false,
    };
    let fill = |test: &str, by_thread: bool| {
        let dir = scratch_dir(test);
        log::open_file(dir.join("nadir.log"), config).expect("open the log file");
        let writer = by_thread.then(writer);
        for n in 0..100 {
            info!("record {n:03}");
        }
        drop(writer);
        log::close_file();
        let files = file_names(&dir).into_iter().map(|name| {
            let text = read(&dir.join(&name));
            let messages: Vec<String> = messages(&text).into_iter().map(String::from).collect();
            (name, messages)
        });
        files.collect::<Vec<_>>()
    };
    let by_calls = fill("rotate_by_calls", false);
    assert_eq!(by_calls.len(), 4);
    assert_eq!(fill("rotate_by_a_thread", true), by_calls);
}

#[test]
fn log_calls_write_their_own_records_again_after_the_last_writer() {
    let _guard = exclusive_logger();
    let path = scratch_dir("writers").join("nadir.log");
    log::open_file(&path, FileConfig::default()).expect("open the log file");
    let (first, second) = (writer(), writer());
    drop(first);
    info!("while the second lives");
    assert!(log::flush(PATIENCE));
    assert_eq!(messages(&read(&path)), ["while the second lives"]);

    drop(second);
    info!("after both");
    // Nothing to wait for: the call wrote it.
    assert!(log::flush(Duration::ZERO));
    assert_eq!(
        messages(&read(&path)),
        ["while the second lives", "after both"]
    );
    log::close_file();
}

#[test]
fn a_file_gets_what_was_logged_while_it_was_open_and_no_more_when_a_thread_writes_it() {
    let _guard = exclusive_logger();
    let dir = scratch_dir("writer_files");
    let [one, two] = ["one.log", "two.log"].map(|name| dir.join(name));
    let _writer = writer();
    let log_numbered = |what: &str| {
        for message in numbered(what, 500) {
            info!("{message}");
        }
    };
    log_numbered("before");
    log::open_file(&one, FileConfig::default()).expect("open the first file");
    log_numbered("one");
    log::open_file(&two, FileConfig::default()).expect("open the second file");
    assert_eq!(messages(&read(&one)), numbered("one", 500));
    log_numbered("two");
    log::close_file();
    assert_eq!(messages(&read(&two)), numbered("two", 500));
    log_numbered("after");
    assert!(log::flush(PATIENCE));
    assert_eq!(messages(&read(&one)), numbered("one", 500));
    assert_eq!(messages(&read(&two)), numbered("two", 500));
}

#[test]
fn a_flush_returns_while_the_logger_is_locked() {
    let _guard = exclusive_logger();
    let _writer = writer();
    info!("a record to read");
    let (flushed, returns) = mpsc::channel();
    let mut last = String::new();
    log::since(0, |record| {
        // The logger is locked in here. A panic could come here too, and its
        // hook flushes on this thread: another stands for it, so that a
        // flush that waits fails the test, and does not hang it.
        if last.is_empty() {
            let flushed = flushed.clone();
            thread::spawn(move || flushed.send(log::flush(PATIENCE)));
            assert_eq!(returns.recv_timeout(PATIENCE), Ok(true));
        }
        last = record.to_string();
    });
    assert!(last.ends_with("a record to read"), "{last}");
}

/// Set in the child process of
/// [`no_log_call_waits_for_a_stderr_that_nobody_reads`]: the folder of the
/// file it makes once its log calls have returned.
const CHILD: &str = "NADIR_CORE_LOG_TEST_FOLDER";

/// The full name of that test, for the child to run alone.
const CHILD_TEST: &str = "no_log_call_waits_for_a_stderr_that_nobody_reads";

/// A pipe that nobody reads holds up whoever writes to it once it is full,
/// as a busy disk does for a while. The child's records are about 180 KB,
/// more than a pipe holds.
#[test]
fn no_log_call_waits_for_a_stderr_that_nobody_reads() {
    let records = numbered("the child's record", 3000);
    if let Some(dir) = env::var_os(CHILD) {
        let _writer = writer();
        for record in &records {
            info!("{record}");
        }
        // The thread is stuck until the parent reads.
        assert!(!log::flush(Duration::from_millis(5)));
        fs::write(Path::new(&dir).join("logged"), "").expect("say that the calls returned");
        return;
    }
    let dir = scratch_dir("stderr_that_nobody_reads");
    let mut child = Command::new(env::current_exe().expect("the test binary"))
        .args([CHILD_TEST, "--exact", "--nocapture", "--test-threads", "1"])
        .env(CHILD, &dir)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the child");
    let start = Instant::now();
    while !dir.join("logged").exists() {
        if start.elapsed() > PATIENCE {
            child.kill().expect("end the child");
            child.wait().expect("the child ended");
            panic!("the log calls had not returned in {PATIENCE:?}");
        }
        if child.try_wait().expect("the child's state").is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let output = child.wait_with_output().expect("read the child's stderr");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(messages(&stderr), records);
}
