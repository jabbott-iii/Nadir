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

//! The programs the Demo page runs, Cargo and the demo, and the threads
//! that read and write their pipes. Each thread sends what it read over a
//! bounded channel, so a program that writes faster than the studio reads
//! waits for it, and the studio never waits on a program: it takes what
//! came each frame.
//!
//! Stopping a program kills it, drops its channels, which ends a thread
//! that waits on one, and joins its threads.

use std::fs::File;
use std::io::{self, BufRead, BufReader, LineWriter, Read, Write};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::str;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread::{self, JoinHandle};

use nadir::log::warn;
use nadir_codec::Limits;
use nadir_codec::diagnostics::{self, Control};

use super::session::{Event, Refusal};

/// The most lines or events each channel from a reader holds.
pub(crate) const CHANNEL: usize = 1024;
/// The most settings that wait for the thread that writes them to the
/// demo: as many as the demo's own channel holds.
pub(crate) const CONTROLS: usize = 64;
/// The longest line of a program's standard error kept whole: the rest of
/// a longer one is passed over.
pub(crate) const MAX_TEXT_LINE: usize = 4 * 1024;
/// The longest line of Cargo's standard output: `cargo metadata` writes
/// its JSON on one line.
pub(crate) const MAX_CARGO_LINE: usize = 64 * 1024 * 1024;
/// The most bytes a session's file holds: what the demo writes past them
/// is shown, and not saved.
pub(crate) const MAX_SESSION_BYTES: u64 = 64 * 1024 * 1024;

/// A program the studio runs, with the channels to the threads that read
/// and write its pipes.
pub(crate) struct Process<C> {
    child: Child,
    /// Dropped before the threads are joined, which ends their waits.
    pub(crate) channels: Option<C>,
    threads: Vec<JoinHandle<()>>,
    /// What the program is, for the log: `Cargo` or `the demo`.
    name: &'static str,
}

impl<C> Process<C> {
    /// Whether the program has ended, and how; `None` while it runs, or if
    /// the system cannot say.
    pub(crate) fn exited(&mut self) -> Option<ExitStatus> {
        match self.child.try_wait() {
            Ok(status) => status,
            Err(error) => {
                warn!("studio: {} cannot be waited on: {error}", self.name);
                None
            }
        }
    }

    /// Stops the program, if it still runs, and its threads, and says how
    /// it ended, if the system says.
    pub(crate) fn stop(&mut self) -> Option<ExitStatus> {
        // An error here is a program that has already ended.
        let _ = self.child.kill();
        self.channels = None;
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                warn!("studio: a thread reading {} panicked", self.name);
            }
        }
        match self.child.wait() {
            Ok(status) => Some(status),
            Err(error) => {
                warn!("studio: how {} ended cannot be learned: {error}", self.name);
                None
            }
        }
    }
}

impl<C> Drop for Process<C> {
    fn drop(&mut self) {
        if self.channels.is_some() || !self.threads.is_empty() {
            self.stop();
        }
    }
}

/// The channels to Cargo's readers: its standard output's lines, and its
/// standard error's.
pub(crate) struct Tool {
    pub(crate) out: Receiver<String>,
    pub(crate) err: Receiver<String>,
}

/// The channels to the demo's threads: its records, its standard error's
/// lines, and the settings to write to it.
pub(crate) struct Pipes {
    pub(crate) events: Receiver<Event>,
    pub(crate) err: Receiver<String>,
    pub(crate) controls: SyncSender<Control>,
}

/// Starts a thread named `name` that runs `run`.
fn spawn(name: &str, run: impl FnOnce() + Send + 'static) -> io::Result<JoinHandle<()>> {
    thread::Builder::new().name(name.to_string()).spawn(run)
}

/// Starts `command`, Cargo, with its standard output and error read a line
/// at a time.
pub(crate) fn start_tool(command: &mut Command) -> io::Result<Process<Tool>> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let output = child
        .stdout
        .take()
        .expect("Cargo's standard output is piped");
    let errors = child
        .stderr
        .take()
        .expect("Cargo's standard error is piped");
    let (out_to, out) = mpsc::sync_channel(CHANNEL);
    let (err_to, err) = mpsc::sync_channel(CHANNEL);
    let mut process = Process {
        child,
        channels: Some(Tool { out, err }),
        threads: Vec::new(),
        name: "Cargo",
    };
    for (name, input, to, most) in [
        (
            "cargo output",
            Box::new(output) as Box<dyn Read + Send>,
            out_to,
            MAX_CARGO_LINE,
        ),
        ("cargo errors", Box::new(errors), err_to, MAX_TEXT_LINE),
    ] {
        match spawn(name, move || read_text(BufReader::new(input), most, &to)) {
            Ok(thread) => process.threads.push(thread),
            Err(error) => {
                process.stop();
                return Err(error);
            }
        }
    }
    Ok(process)
}

/// Starts `command`, the demo: its records read from its standard output,
/// and saved to `session` while it can be written; its standard error read
/// a line at a time; and the settings sent to it written to its standard
/// input, `first` before the rest.
pub(crate) fn start_demo(
    command: &mut Command,
    session: Option<File>,
    first: &[Control],
) -> io::Result<Process<Pipes>> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let input = child
        .stdin
        .take()
        .expect("the demo's standard input is piped");
    let output = child
        .stdout
        .take()
        .expect("the demo's standard output is piped");
    let errors = child
        .stderr
        .take()
        .expect("the demo's standard error is piped");
    let (events_to, events) = mpsc::sync_channel(CHANNEL);
    let (err_to, err) = mpsc::sync_channel(CHANNEL);
    let (controls, controls_from) = mpsc::sync_channel(CONTROLS);
    let mut process = Process {
        child,
        channels: Some(Pipes {
            events,
            err,
            controls,
        }),
        threads: Vec::new(),
        name: "the demo",
    };
    let saving = session.map(|file| Saving {
        file: LineWriter::new(file),
        written: 0,
    });
    let first = first.to_vec();
    let threads = [
        spawn("demo records", move || {
            read_records(BufReader::new(output), &events_to, saving);
        }),
        spawn("demo errors", move || {
            read_text(BufReader::new(errors), MAX_TEXT_LINE, &err_to);
        }),
        spawn("demo settings", move || {
            write_controls(input, &first, &controls_from);
        }),
    ];
    for thread in threads {
        match thread {
            Ok(thread) => process.threads.push(thread),
            Err(error) => {
                process.stop();
                return Err(error);
            }
        }
    }
    Ok(process)
}

/// Starts a thread that reads the session's file `file` as a demo's
/// output, without saving it again; the channel of its events.
pub(crate) fn read_session(file: File) -> io::Result<(Receiver<Event>, JoinHandle<()>)> {
    let (events_to, events) = mpsc::sync_channel(CHANNEL);
    let thread = spawn("session reader", move || {
        read_records(BufReader::new(file), &events_to, None);
    })?;
    Ok((events, thread))
}

/// A session's file being written, and how many bytes it holds.
pub(crate) struct Saving {
    file: LineWriter<File>,
    written: u64,
}

impl Saving {
    /// Saves `line`, a record's line without its line break; why it can
    /// save no more, if it cannot.
    fn save(&mut self, line: &[u8]) -> Result<(), String> {
        let length = line.len() as u64 + 1;
        if self.written + length > MAX_SESSION_BYTES {
            return Err(format!(
                "the session's file holds {} MiB, the most it holds",
                MAX_SESSION_BYTES / (1024 * 1024)
            ));
        }
        self.file
            .write_all(line)
            .and_then(|()| self.file.write_all(b"\n"))
            .map_err(|error| format!("the session's file cannot be written: {error}"))?;
        self.written += length;
        Ok(())
    }
}

/// Reads a line of at most `most` bytes and its line break from `input`
/// into `bytes`; `Ok(None)` at the end, and `Ok(Some(true))` for a line
/// that was longer, whose rest is passed over.
fn read_line(
    input: &mut impl BufRead,
    most: usize,
    bytes: &mut Vec<u8>,
) -> io::Result<Option<bool>> {
    bytes.clear();
    // Room for the line break, `\r\n` at most.
    let limit = most as u64 + 2;
    let read = (&mut *input).take(limit).read_until(b'\n', bytes)?;
    if read == 0 {
        return Ok(None);
    }
    let whole = bytes.ends_with(b"\n");
    if whole {
        bytes.pop();
        if bytes.ends_with(b"\r") {
            bytes.pop();
        }
    } else if read as u64 == limit {
        input.skip_until(b'\n')?;
    }
    Ok(Some(bytes.len() > most))
}

/// Reads the demo's records from `output` and sends each line's event to
/// `events`, then [`Event::Ended`], until the output ends or the studio
/// stops listening. Each record's line is saved to `saving` while it can
/// be; once it cannot, [`Event::Unsaved`] says why.
///
/// A line is read within `diagnostics::MAX_LINE_BYTES` and its line break:
/// a longer one is refused, and passed over to its end.
pub(crate) fn read_records(
    mut output: impl BufRead,
    events: &SyncSender<Event>,
    mut saving: Option<Saving>,
) {
    let mut bytes = Vec::new();
    let mut line = 0;
    let ended = loop {
        let long = match read_line(&mut output, diagnostics::MAX_LINE_BYTES, &mut bytes) {
            Ok(None) => break None,
            Ok(Some(long)) => long,
            Err(error) => break Some(format!("its output cannot be read: {error}")),
        };
        line += 1;
        let event = if long {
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
                Ok(text) => match diagnostics::read(text, Limits::default()) {
                    Ok(record) => Event::Record { line, record },
                    Err(error) => Event::Refused {
                        line,
                        why: Refusal::Record(error),
                    },
                },
            }
        };
        if matches!(event, Event::Record { .. })
            && let Some(save) = &mut saving
            && let Err(why) = save.save(&bytes)
        {
            saving = None;
            if events.send(Event::Unsaved(why)).is_err() {
                return;
            }
        }
        if events.send(event).is_err() {
            // The studio stopped listening: it is stopping the demo.
            return;
        }
    };
    // Whether the studio still listens or not, this thread is done.
    let _ = events.send(Event::Ended(ended));
}

/// Reads `input` a line at a time, each cut to `most` bytes, its line
/// break left out and what is not UTF-8 replaced, and sends each to
/// `lines`, until it ends, cannot be read, or the studio stops listening.
pub(crate) fn read_text(mut input: impl BufRead, most: usize, lines: &SyncSender<String>) {
    let mut bytes = Vec::new();
    while let Ok(Some(_)) = read_line(&mut input, most, &mut bytes) {
        let mut end = bytes.len().min(most);
        // At a character's boundary, where the bytes are UTF-8.
        while end > 0 && end < bytes.len() && (bytes[end] & 0xC0) == 0x80 {
            end -= 1;
        }
        let text = String::from_utf8_lossy(&bytes[..end]).into_owned();
        if lines.send(text).is_err() {
            return;
        }
    }
}

/// Writes `first`, then each setting that comes from `controls`, to the
/// demo's standard input, a line each, until the studio stops sending or
/// the demo stops reading.
fn write_controls(mut input: ChildStdin, first: &[Control], controls: &Receiver<Control>) {
    let mut write = |control: &Control| match diagnostics::write_control(control) {
        Ok(line) => input
            .write_all(line.as_bytes())
            .and_then(|()| input.flush())
            .is_ok(),
        Err(error) => {
            warn!("studio: a setting for the demo cannot be written: {error}");
            true
        }
    };
    for control in first {
        if !write(control) {
            return;
        }
    }
    while let Ok(control) = controls.recv() {
        if !write(&control) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::fs::{self, File};
    use std::io::Cursor;
    use std::path::PathBuf;

    use nadir::log::Level;
    use nadir_codec::diagnostics::{Log, Record};

    use super::*;

    fn lines(input: &[u8], most: usize) -> Vec<(String, bool)> {
        let mut input = Cursor::new(input);
        let mut bytes = Vec::new();
        let mut lines = Vec::new();
        while let Some(long) = read_line(&mut input, most, &mut bytes).expect("read") {
            lines.push((String::from_utf8_lossy(&bytes).into_owned(), long));
        }
        lines
    }

    fn line(text: &str, long: bool) -> (String, bool) {
        (text.to_string(), long)
    }

    #[test]
    fn a_line_is_read_without_its_break_and_a_longer_one_is_marked() {
        assert_eq!(
            lines(b"abc\r\ndef\n\nghi", 3),
            [
                line("abc", false),
                line("def", false),
                line("", false),
                line("ghi", false)
            ]
        );
        // One past the most, with its break in the bytes read, and one
        // whose rest is passed over to its break.
        assert_eq!(
            lines(b"abcd\nabcdefgh\nxy\n", 3),
            [line("abcd", true), line("abcde", true), line("xy", false)]
        );
        // A long last line with no break.
        assert_eq!(lines(b"abcdefgh", 3), [line("abcde", true)]);
        assert_eq!(lines(b"", 3), []);
    }

    fn file(name: &str) -> PathBuf {
        let path =
            env::temp_dir().join(format!("nadir-studio-pipes-{name}-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        path
    }

    fn record(tick: u64) -> String {
        diagnostics::write(&Record::Log(Log {
            tick,
            level: Level::Info,
            target: "game".to_string(),
            message: format!("tick {tick}"),
        }))
        .expect("a line")
    }

    /// The events `read_records` sends for `output`, saving to `saving`.
    fn events(output: &[u8], saving: Option<Saving>) -> Vec<Event> {
        let (sender, receiver) = mpsc::sync_channel(CHANNEL);
        read_records(Cursor::new(output), &sender, saving);
        drop(sender);
        receiver.iter().collect()
    }

    #[test]
    fn each_line_is_a_record_or_refused_and_the_records_are_saved() {
        let path = file("saved");
        let saving = Saving {
            file: LineWriter::new(File::create(&path).expect("created")),
            written: 0,
        };
        let mut output = record(1).into_bytes();
        output.extend_from_slice(b"\xff\n");
        output.extend(vec![b'a'; diagnostics::MAX_LINE_BYTES + 1]);
        output.push(b'\n');
        output.extend_from_slice(b"{}\n");
        output.extend_from_slice(record(2).trim_end().as_bytes());
        let events = events(&output, Some(saving));
        assert_eq!(events.len(), 6, "{events:?}");
        assert!(
            matches!(&events[0], Event::Record { line: 1, record: Record::Log(log) } if log.tick == 1)
        );
        assert!(matches!(
            &events[1],
            Event::Refused {
                line: 2,
                why: Refusal::NotUtf8
            }
        ));
        assert!(matches!(
            &events[2],
            Event::Refused {
                line: 3,
                why: Refusal::TooLong
            }
        ));
        assert!(matches!(
            &events[3],
            Event::Refused {
                line: 4,
                why: Refusal::Record(_)
            }
        ));
        assert!(
            matches!(&events[4], Event::Record { line: 5, record: Record::Log(log) } if log.tick == 2)
        );
        assert!(matches!(&events[5], Event::Ended(None)));
        // The records alone are saved, each on a line.
        let saved = fs::read_to_string(&path).expect("read");
        assert_eq!(saved, format!("{}{}", record(1), record(2)));
        fs::remove_file(&path).expect("removed");
    }

    #[test]
    fn a_full_session_file_says_so_once_and_saves_no_more() {
        let path = file("full");
        let first = record(1);
        // Room for the first record alone.
        let saving = Saving {
            file: LineWriter::new(File::create(&path).expect("created")),
            written: MAX_SESSION_BYTES - first.len() as u64,
        };
        let output = format!("{first}{}{}", record(2), record(3));
        let events = events(output.as_bytes(), Some(saving));
        assert_eq!(events.len(), 5, "{events:?}");
        assert!(matches!(&events[0], Event::Record { line: 1, .. }));
        assert!(
            matches!(&events[1], Event::Unsaved(why) if why == "the session's file holds 64 MiB, the most it holds")
        );
        assert!(matches!(&events[2], Event::Record { line: 2, .. }));
        assert!(matches!(&events[3], Event::Record { line: 3, .. }));
        assert!(matches!(&events[4], Event::Ended(None)));
        assert_eq!(fs::read_to_string(&path).expect("read"), first);
        fs::remove_file(&path).expect("removed");
    }

    #[test]
    fn the_reader_stops_when_the_studio_stops_listening() {
        let (sender, receiver) = mpsc::sync_channel(CHANNEL);
        drop(receiver);
        let output = record(1).repeat(CHANNEL * 2);
        // Returns, rather than waiting on a channel no one reads.
        read_records(Cursor::new(output.as_bytes()), &sender, None);
    }

    #[test]
    fn a_text_line_is_cut_to_the_most_at_a_character_s_boundary() {
        let (sender, receiver) = mpsc::sync_channel(CHANNEL);
        read_text(
            Cursor::new("hhhé\nhél\nok\n\u{ff}\n".as_bytes()),
            4,
            &sender,
        );
        drop(sender);
        let lines: Vec<String> = receiver.iter().collect();
        assert_eq!(lines, ["hhh", "hél", "ok", "\u{ff}"]);
        // Bytes that are not UTF-8 are replaced.
        let (sender, receiver) = mpsc::sync_channel(CHANNEL);
        read_text(Cursor::new(b"a\xffb\n".as_slice()), 8, &sender);
        drop(sender);
        assert_eq!(receiver.iter().collect::<Vec<_>>(), ["a\u{fffd}b"]);
    }
}
