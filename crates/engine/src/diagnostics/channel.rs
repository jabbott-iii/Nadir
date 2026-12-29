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

//! The channel on the standard output and input, which [`App::run`]
//! starts: a thread that writes the records the main thread sends, one
//! line each, and a thread that reads the studio's lines and sends the
//! settings on. The main thread never waits for either: it drops what the
//! writer has no room for (ADR-0113). The writer locks the standard output
//! for one line at a time, so what the game prints there goes out between
//! the lines.
//!
//! [`App::run`]: crate::App::run

use std::io::{self, BufRead, Write};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use nadir_codec::diagnostics::{self as format, ErrorKind};
use nadir_codec::{CodecError, Limits};
use nadir_core::log::{Level, warn};

use super::{Control, Record};

/// The target of a log record whose own the format does not take: a
/// record logged through `nadir_core::log::__log` with any text as its
/// target, say.
pub(super) const UNKNOWN_TARGET: &str = "unknown";

/// How long the game waits, as it ends, for the writer to write what it
/// was sent.
const FINISH: Duration = Duration::from_secs(1);

/// The channel's threads: the writer, which the game waits for as it ends,
/// and the reader, which is left blocked on the standard input until the
/// process ends.
#[derive(Debug)]
pub(crate) struct Stdio {
    writer: JoinHandle<()>,
    /// Says when the writer is done.
    done: Receiver<()>,
}

impl Stdio {
    /// Waits for the writer to write what it was sent and end, once the
    /// game has let go of the channel, for a second at most.
    pub(crate) fn finish(self) {
        if self.done.recv_timeout(FINISH).is_ok() {
            // It sent `done` as it ended: the join does not wait.
            if self.writer.join().is_err() {
                warn!("the diagnostics writer panicked");
            }
        } else {
            warn!(
                "the diagnostics writer had not written everything after {} s: the rest is lost",
                FINISH.as_secs()
            );
        }
    }
}

/// Starts the writer, on the standard output, of what comes out of
/// `records`, and the reader, from the standard input, of what goes into
/// `controls`.
pub(super) fn start(controls: SyncSender<Control>, records: Receiver<Record>) -> io::Result<Stdio> {
    let (done_in, done) = sync_channel(1);
    let writer = thread::Builder::new()
        .name("nadir-diagnostics-out".to_string())
        .spawn(move || {
            // Not `stdout().lock()`: this thread would hold the lock until
            // the game ends, and the game's first `println!` would wait for
            // it until then. `Stdout` locks for each write alone.
            write_records(&records, io::stdout());
            // The game may have stopped waiting.
            let _ = done_in.send(());
        })?;
    thread::Builder::new()
        .name("nadir-diagnostics-in".to_string())
        .spawn(move || read_controls(io::stdin().lock(), &controls))?;
    Ok(Stdio { writer, done })
}

/// Writes each record that comes out of `records` to `out` as its line,
/// until the game lets go of the channel or a write fails. Each line is
/// one write, so that nothing the game prints lands inside it. A record the
/// format refuses, which the game should never send, is logged and left
/// out. Returns `out`.
pub(super) fn write_records<W: Write>(records: &Receiver<Record>, mut out: W) -> W {
    for record in records {
        // The line ends in `\n` already.
        let line = match format::write(&record) {
            Ok(line) => line,
            Err(error) => {
                warn!("a diagnostics record is not written: {error}");
                continue;
            }
        };
        // Each line goes out as it comes, so that the studio sees it live.
        if let Err(error) = out.write_all(line.as_bytes()).and_then(|()| out.flush()) {
            warn!("the diagnostics channel's output failed: {error}");
            return out;
        }
    }
    out
}

/// What [`read_line`] read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// A line, in the buffer, its line break included.
    Read,
    /// A line longer than the limit, read and dropped.
    TooLong,
    /// The end of the input, with nothing more.
    End,
}

/// Reads a line of at most `max` bytes, its line break aside, into `line`,
/// which it empties first. A longer line is read to its end and dropped,
/// keeping at most `max` + 2 bytes of it at any time.
pub(super) fn read_line(
    input: &mut impl BufRead,
    line: &mut Vec<u8>,
    max: usize,
) -> io::Result<Line> {
    line.clear();
    let mut too_long = false;
    loop {
        let available = match input.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(match (too_long, line.is_empty()) {
                (true, _) => Line::TooLong,
                (false, true) => Line::End,
                (false, false) => Line::Read,
            });
        }
        let (chunk, ends) = match available.iter().position(|&byte| byte == b'\n') {
            Some(at) => (&available[..=at], true),
            None => (available, false),
        };
        let used = chunk.len();
        // Room for a `\r\n` past the limit, which the line's reader checks.
        if !too_long && line.len().saturating_add(used) > max.saturating_add(2) {
            too_long = true;
            line.clear();
        }
        if !too_long {
            line.extend_from_slice(chunk);
        }
        input.consume(used);
        if ends {
            return Ok(if too_long { Line::TooLong } else { Line::Read });
        }
    }
}

/// Reads the studio's lines from `input` and sends each setting into
/// `controls`, until the input ends, fails, or gives a version newer than
/// the game reads, or the game lets go of the channel. The first line is
/// the studio's `studio` line; a line before it, a second one, and a line
/// the format refuses are logged and left out.
pub(super) fn read_controls(mut input: impl BufRead, controls: &SyncSender<Control>) {
    let mut line = Vec::new();
    let mut studio = false;
    let mut number: u64 = 0;
    loop {
        let read = match read_line(&mut input, &mut line, format::MAX_LINE_BYTES) {
            Ok(read) => read,
            Err(error) => {
                warn!("the studio's settings are not read any more: {error}");
                return;
            }
        };
        number += 1;
        let text = match read {
            Line::End => return,
            Line::TooLong => {
                warn!(
                    "the studio's line {number} is refused: it is longer than {} bytes",
                    format::MAX_LINE_BYTES
                );
                continue;
            }
            Line::Read => match std::str::from_utf8(&line) {
                Ok(text) => text,
                Err(_) => {
                    warn!("the studio's line {number} is refused: it is not UTF-8");
                    continue;
                }
            },
        };
        match format::read_control(text, Limits::default()) {
            Ok(Control::Studio { .. }) if studio => {
                warn!("the studio's line {number} is refused: a second `studio` line");
            }
            Ok(Control::Studio { .. }) => studio = true,
            Ok(control) if studio => {
                if controls.send(control).is_err() {
                    return;
                }
            }
            Ok(_) => warn!(
                "the studio's line {number} is refused: the first line must be its `studio` line"
            ),
            Err(
                error @ CodecError::Diagnostics {
                    kind: ErrorKind::NewerVersion { .. },
                    ..
                },
            ) => {
                warn!("the studio's settings are not read: its line {number}: {error}");
                return;
            }
            Err(error) => warn!("the studio's line {number} is refused: {error}"),
        }
    }
}

/// The level, target and message of a record of the log, as
/// `nadir_core::log::since` gives it: `<time> <LEVEL> <target>: <message>`.
/// `None` for a line not of that shape, which the log never gives.
pub(super) fn parse_log_line(line: &str) -> Option<(Level, &str, &str)> {
    let (_time, rest) = line.split_once(' ')?;
    let (name, rest) = rest.split_once(' ')?;
    let level = [
        Level::Error,
        Level::Warn,
        Level::Info,
        Level::Debug,
        Level::Trace,
    ]
    .into_iter()
    .find(|level| level.as_str() == name)?;
    // The level is padded to five characters.
    let (target, message) = rest.trim_start_matches(' ').split_once(": ")?;
    Some((level, target, message))
}
