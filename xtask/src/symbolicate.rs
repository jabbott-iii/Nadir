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

//! `cargo xtask symbolicate REPORT [--symbols DIR]`: prints a crash report
//! with the function, file and line of each frame of its program, or a
//! crash dump's comment and the stack of the thread that crashed, from the
//! symbols that `cargo xtask dist` keeps (`docs/05-release.md`,
//! "Symbolication"; ADR-0096, ADR-0098).
//!
//! 1. Reads the report, its first 1 MiB, or the comment of the crash dump,
//!    a minidump that the engine writes on Windows, which starts with
//!    `MDMP`: the engine's version (`Engine:`), the program's file name,
//!    target and load address (`Program:`), and the report's backtrace's
//!    frames, each with its address. Each control character in it but a
//!    tab is written as `\u{…}`, as Rust escapes it, before anything is
//!    printed.
//! 2. Finds the release's symbols, `nadir-<version>-<target>-symbols`,
//!    `.tar.gz` for Linux and `.zip` for Windows, in `DIR` or `target/dist`,
//!    and unpacks it with `tar` into `target/symbolicate`.
//! 3. For a report from Linux, checks that the program there is
//!    position-independent (ELF type `ET_DYN`): only then is an address
//!    less the load address the address in the file. Then it runs binutils'
//!    `addr2line` once over the offsets of the first 1,024 frames: each
//!    frame's address,
//!    less the load address, less one. A frame's address is where its call
//!    returns to, the instruction after the call, so one byte back is the
//!    call itself, as std looks it up too.
//! 4. For a report from Windows, reads where the program asks to be loaded
//!    and how much memory it takes, from its PE headers. Then it runs cdb,
//!    the console debugger of Debugging Tools for Windows, once, over the
//!    program opened as a dump, and asks it with `ln` for the symbol nearest
//!    each of the first 1,024 frames' offset in the program, from the
//!    program's PDB, never from the path that a program or a dump names
//!    for its PDB (cdb's `-sicv`).
//! 5. Prints the report, each frame found followed by its function, file
//!    and line (and on Linux, the calls inlined into it). A frame of
//!    another library is found nowhere, and stays as it is.
//! 6. For a dump, prints its comment, then what cdb says of it with the
//!    PDBs: the exception, the registers of the thread that raised it, and
//!    its stack, each frame with its file and line where the symbols have
//!    them.
//!
//! cdb runs on Windows alone, so reports and dumps from Windows are read on
//! Windows. macOS's reports are read from roadmap task M1.6 on.

use std::env::consts;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use nadir_core::CoreError;
use nadir_core::cli::Args;

use crate::error::Error;
use crate::site;

/// Where the symbols are looked for without `--symbols`: where `cargo
/// xtask dist` writes them.
const SYMBOLS: &str = "target/dist";

/// Where the symbols are unpacked.
const WORK: &str = "target/symbolicate";

/// The most read of a report. The engine's stay under about 1 MB, the
/// log's 200 records of at most 4 KiB each taking the most of it; a report
/// cut here keeps its backtrace, which comes before the log, unless the
/// backtrace is about 1 MB itself.
const MAX_REPORT_BYTES: u64 = 1024 * 1024;

/// The most frames of a report looked up, and the rest left as they are.
/// A backtrace has some tens, or some thousands where a function calls
/// itself; 1 MiB of the shortest frames, some 100,000, would overflow
/// `addr2line`'s command line, and keep cdb busy for minutes.
const MAX_FRAMES: usize = 1024;

/// How far the lines that `addr2line` and cdb give are indented below
/// their frame's: past the frame's number, as std indents a frame's file.
const INDENT: &str = "             ";

/// What the engine writes for a program whose file name it could not read.
const UNKNOWN_PROGRAM: &str = "an unknown program";

/// What `addr2line -p` prints for an address it found nothing at.
const NOT_FOUND: &str = "?? ??:0";

/// What a minidump starts with: its signature, the `u32` `0x504d444d` in
/// little-endian order (`minidumpapiset.h`, `MINIDUMP_SIGNATURE`).
const MINIDUMP_SIGNATURE: &[u8; 4] = b"MDMP";

/// The low 16 bits of a minidump's version (`minidumpapiset.h`,
/// `MINIDUMP_VERSION`).
const MINIDUMP_VERSION: u32 = 0xa793;

/// The type of a minidump's stream of text in UTF-16, which the engine
/// writes a report's head into (`minidumpapiset.h`, `CommentStreamW`).
const COMMENT_STREAM_W: u32 = 11;

/// The most streams read of a minidump's directory: the system writes
/// some 20.
const MAX_STREAMS: u32 = 4096;

/// The most bytes read of a minidump's comment: the engine's are some
/// hundreds.
const MAX_COMMENT_BYTES: u32 = 64 * 1024;

/// How many bytes of a Windows program are read for its PE headers, which
/// the linker puts in its first 1,024.
const PE_HEADER_BYTES: u64 = 4096;

/// What the cdb script echoes before what it asks of each frame.
const FRAME_MARK: &str = "NADIR-SYMBOLICATE-FRAME";

/// What the cdb script echoes before what it asks of a dump.
const BEGIN_MARK: &str = "NADIR-SYMBOLICATE-BEGIN";

/// What the cdb script echoes once it has asked everything.
const END_MARK: &str = "NADIR-SYMBOLICATE-END";

/// What cdb is asked of a dump: the exception (`.lastevent`), the registers
/// of the thread that raised it (`.ecxr`, which also makes its stack the
/// one that `kn` prints), and that stack, up to 256 frames, numbered.
const DUMP_SCRIPT: &str = "\
.echo NADIR-SYMBOLICATE-BEGIN
.lastevent
.ecxr
kn 0x100
.echo NADIR-SYMBOLICATE-END
q
";

/// Runs `cargo xtask symbolicate` with the arguments after `symbolicate`.
/// Returns whether any frame was found in the symbols.
pub(crate) fn command(mut args: Args, root: &Path, out: &mut dyn Write) -> Result<bool, Error> {
    let usage = |error: CoreError| Error::Usage(error.to_string());
    let symbols = args
        .value("--symbols")
        .map_err(usage)?
        .map_or_else(|| root.join(SYMBOLS), PathBuf::from);
    let rest = args.finish().map_err(usage)?;
    let [report] = rest.as_slice() else {
        return Err(Error::Usage(format!(
            "`symbolicate` takes one crash report and `--symbols DIR`, but got {} other \
             arguments",
            rest.len()
        )));
    };
    let path = PathBuf::from(report);
    let refused = |detail: String| Error::Symbolicate {
        path: path.clone(),
        detail,
    };
    let work = root.join(WORK);
    let (head, found, total, cut) = match read_input(&path)? {
        Input::Report { text, cut } => {
            let report = Report::parse(&text).map_err(refused)?;
            readable_here(report.head.system, consts::OS).map_err(refused)?;
            let (archive, folder) = find_symbols(&symbols, &report.head, &work).map_err(refused)?;
            let program = folder.join(&report.head.program);
            let found = match report.head.system {
                System::Linux => {
                    let header = read_header(&program, 64)?;
                    position_independent(&header).map_err(|why| {
                        refused(format!(
                            "its program in the symbols, `{}`, {why}",
                            program.display()
                        ))
                    })?;
                    symbolicate(&text, &report, &program, out)?
                }
                System::Windows => {
                    let cdb = cdb().map_err(refused)?;
                    let header = read_header(&program, PE_HEADER_BYTES)?;
                    let image = Image::read(&header).map_err(|why| {
                        refused(format!(
                            "its program in the symbols, `{}`, {why}",
                            program.display()
                        ))
                    })?;
                    let run = Cdb {
                        cdb: &cdb,
                        symbols: &folder,
                        work: &work,
                    };
                    run.frames(&text, &report, &program, image, out)?
                }
            };
            (
                report.head,
                (archive, found),
                Some(report.frames.len()),
                cut,
            )
        }
        Input::Dump(comment) => {
            let head = Head::parse(&comment).map_err(refused)?.0;
            if head.system != System::Windows {
                return Err(refused(format!(
                    "it is a minidump, which only Windows writes, but its `Program:` line names \
                     {}",
                    head.triple
                )));
            }
            readable_here(head.system, consts::OS).map_err(refused)?;
            let (archive, folder) = find_symbols(&symbols, &head, &work).map_err(refused)?;
            let cdb = cdb().map_err(refused)?;
            let run = Cdb {
                cdb: &cdb,
                symbols: &folder,
                work: &work,
            };
            let found = run.dump(&path, &comment, out)?;
            (head, (archive, found), None, false)
        }
    };
    let (archive, found) = found;
    let archive_name = archive
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let summary = match (found, total) {
        (0, Some(total)) => format!(
            "symbolicate: no frame of {total} was found in {archive_name}: are these the symbols \
             of the build that wrote the report?"
        ),
        (0, None) => format!(
            "symbolicate: no frame of the crashed thread has a file and line from \
             {archive_name}: are these the symbols of the build that wrote the dump?"
        ),
        (found, Some(total)) => format!(
            "symbolicate: {found} of {total} frames found in the symbols of {}, in {archive_name}",
            head.program
        ),
        (found, None) => format!(
            "symbolicate: {found} frames of the crashed thread have a file and line, from the \
             symbols of {}, in {archive_name}",
            head.program
        ),
    };
    writeln!(out, "{summary}").map_err(Error::Output)?;
    for note in notes(total, cut) {
        writeln!(out, "{note}").map_err(Error::Output)?;
    }
    Ok(found > 0)
}

/// What `symbolicate` says after its summary of a report of `total` frames
/// that was `cut`, if anything: that it looked up only the first
/// [`MAX_FRAMES`], and read only the first [`MAX_REPORT_BYTES`].
fn notes(total: Option<usize>, cut: bool) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(total) = total.filter(|&total| total > MAX_FRAMES) {
        notes.push(format!(
            "symbolicate: only the first {MAX_FRAMES} of the {total} frames were looked up; the \
             rest are as the report gives them"
        ));
    }
    if cut {
        notes.push(format!(
            "symbolicate: only the first {} MiB of the report was read",
            MAX_REPORT_BYTES >> 20
        ));
    }
    notes
}

/// What `symbolicate` is given: a crash report's text, or a crash dump's
/// comment, each [`printable`].
#[derive(Debug, PartialEq, Eq)]
enum Input {
    /// A report's text, and whether it was cut at [`MAX_REPORT_BYTES`].
    Report {
        /// The text.
        text: String,
        /// Whether the file held more.
        cut: bool,
    },
    /// A minidump's comment.
    Dump(String),
}

/// Reads the file at `path`: a minidump's comment if it starts with
/// [`MINIDUMP_SIGNATURE`], or else a report's text, its first
/// [`MAX_REPORT_BYTES`], with what is not UTF-8 replaced. Either is made
/// [`printable`].
fn read_input(path: &Path) -> Result<Input, Error> {
    let read = |source| Error::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut file = File::open(path).map_err(read)?;
    let mut signature = Vec::new();
    Read::by_ref(&mut file)
        .take(4)
        .read_to_end(&mut signature)
        .map_err(read)?;
    if signature == MINIDUMP_SIGNATURE {
        let comment = dump_comment(&mut file).map_err(|detail| Error::Symbolicate {
            path: path.to_path_buf(),
            detail,
        })?;
        return Ok(Input::Dump(printable(&comment)));
    }
    file.seek(SeekFrom::Start(0)).map_err(read)?;
    let mut bytes = Vec::new();
    // A byte past the most, which tells a report cut there from one that
    // ends there.
    file.take(MAX_REPORT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    let most = usize::try_from(MAX_REPORT_BYTES).expect("1 MiB fits in a usize");
    let cut = bytes.len() > most;
    bytes.truncate(most);
    Ok(Input::Report {
        text: printable(&String::from_utf8_lossy(&bytes)),
        cut,
    })
}

/// `text`, line by line, with each control character in it but a tab
/// written as `\u{…}`, as Rust escapes it (`\u{1b}` for escape). A report's
/// message and log records, and a dump's comment, can hold any text, and
/// a terminal reads an escape sequence among what it prints as a command:
/// to move its cursor back over the lines before, to set its window's
/// title, or in some terminals to write to the clipboard. A line's end,
/// `\n` or `\r\n`, is not escaped: it ends the line.
fn printable(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(printable_line).collect();
    lines.join("\n")
}

/// `line` with each control character but a tab written as `\u{…}`
/// ([`printable`]).
fn printable_line(line: &str) -> String {
    let mut printable = String::with_capacity(line.len());
    for character in line.chars() {
        if character.is_control() && character != '\t' {
            printable.extend(character.escape_unicode());
        } else {
            printable.push(character);
        }
    }
    printable
}

/// The comment of the minidump `dump`, or why it has none: the head of a
/// report, which the engine writes into its dumps (ADR-0098).
///
/// A minidump starts with a header whose first four fields are
/// little-endian `u32`s: its signature, its version, how many streams it
/// holds, and where their directory starts. Each entry of the directory is
/// three more: the stream's type, its size in bytes, and where it starts
/// (`minidumpapiset.h`, `MINIDUMP_HEADER` and `MINIDUMP_DIRECTORY`). The
/// comment is the stream of type [`COMMENT_STREAM_W`], in UTF-16 ending
/// with a NUL.
fn dump_comment(dump: &mut (impl Read + Seek)) -> Result<String, String> {
    let header = read_at(dump, 0, 16)?;
    let field = |at: usize| u32_at(&header, at);
    if header.get(..4) != Some(MINIDUMP_SIGNATURE.as_slice()) {
        return Err("it is not a minidump".to_string());
    }
    let version = field(4);
    if version & 0xffff != MINIDUMP_VERSION {
        return Err(format!(
            "it is a minidump of an unknown version ({version:#x})"
        ));
    }
    let count = field(8);
    if count > MAX_STREAMS {
        return Err(format!(
            "its directory claims {count} streams, more than the {MAX_STREAMS} read"
        ));
    }
    // At most 4,096 entries of 12 bytes: no overflow.
    let directory = read_at(dump, field(12), count * 12)?;
    let (size, start) = directory
        .as_chunks::<12>()
        .0
        .iter()
        .find(|entry| u32_at(*entry, 0) == COMMENT_STREAM_W)
        .map(|entry| (u32_at(entry, 4), u32_at(entry, 8)))
        .ok_or("it has no comment, so the engine did not write it")?;
    if size > MAX_COMMENT_BYTES {
        return Err(format!(
            "its comment is {size} bytes, more than the {MAX_COMMENT_BYTES} read"
        ));
    }
    if size % 2 != 0 {
        return Err(format!(
            "its comment is {size} bytes, an odd number, so it is not UTF-16"
        ));
    }
    let bytes = read_at(dump, start, size)?;
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| u16::from_le_bytes(pair))
        .collect();
    Ok(String::from_utf16_lossy(&units)
        .trim_end_matches('\0')
        .to_string())
}

/// The `length` bytes of `dump` from `start`, or why they cannot be read.
fn read_at(dump: &mut (impl Read + Seek), start: u32, length: u32) -> Result<Vec<u8>, String> {
    let cannot = |error: io::Error| format!("it cannot be read: {error}");
    dump.seek(SeekFrom::Start(start.into())).map_err(cannot)?;
    let mut bytes = Vec::new();
    dump.take(length.into())
        .read_to_end(&mut bytes)
        .map_err(cannot)?;
    if u32::try_from(bytes.len()) == Ok(length) {
        Ok(bytes)
    } else {
        Err(format!(
            "it is cut short: {length} bytes from byte {start} are not all there"
        ))
    }
}

/// The little-endian `u32` at byte `at` of `bytes`, or 0 past their end,
/// which callers rule out by the length they read.
fn u32_at(bytes: &[u8], at: usize) -> u32 {
    bytes
        .get(at..)
        .and_then(|rest| rest.first_chunk::<4>())
        .map_or(0, |&chunk| u32::from_le_bytes(chunk))
}

/// The systems whose reports `symbolicate` reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    /// Linux, whose frames `addr2line` finds.
    Linux,
    /// Windows, whose frames cdb finds.
    Windows,
}

/// What a crash report's head, or a crash dump's comment, says of the build
/// that wrote it.
#[derive(Debug, PartialEq, Eq)]
struct Head {
    /// The engine's version, as `nadir_engine` gave it.
    version: String,
    /// The system the program ran on.
    system: System,
    /// The release target the program was built for.
    triple: String,
    /// The program's file name.
    program: String,
}

impl Head {
    /// Reads the `Engine:` and `Program:` lines of `text`, or says why it
    /// cannot be symbolicated. Returns the head, and the end of the
    /// `Program:` line, which says where the program was loaded.
    fn parse(text: &str) -> Result<(Self, &str), String> {
        let field = |name: &str| {
            text.lines()
                .find_map(|line| line.strip_prefix(name))
                .map(str::trim)
        };
        let engine = field("Engine:")
            .ok_or("it has no `Engine:` line, so it is not a Nadir crash report")?;
        let version = engine
            .strip_prefix("nadir_engine ")
            .and_then(|rest| rest.split(',').next())
            .filter(|version| !version.is_empty())
            .ok_or_else(|| format!("its `Engine:` line, `{engine}`, gives no version"))?;
        // The version names the symbols' archive and the folder it is
        // unpacked to, which is emptied first, and goes into cdb's paths:
        // `/`, `\`, `..` or `;` from a report must not reach them.
        if !is_version(version) {
            return Err(format!(
                "its `Engine:` line gives the version {version:?}, which is not a release's: \
                 a version has only letters, digits, `.`, `+` and `-`"
            ));
        }
        let program = field("Program:").ok_or(
            "it has no `Program:` line: crash reports have one from roadmap task M11.9 on",
        )?;
        let mut parts = program.rsplitn(3, ", ");
        let (Some(loaded), Some(target), Some(name)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(format!(
                "its `Program:` line, `{program}`, is not a name, a target and a load address"
            ));
        };
        let (system, triple) = triple(target)?;
        if name == UNKNOWN_PROGRAM || !is_file_name(name) {
            return Err(format!(
                "its `Program:` line does not name a program's file: `{name}`"
            ));
        }
        let head = Self {
            version: version.to_string(),
            system,
            triple,
            program: name.to_string(),
        };
        Ok((head, loaded))
    }

    /// The name of the symbols' archive, without its extension, as `cargo
    /// xtask dist` names it.
    fn symbols_stem(&self) -> String {
        format!("nadir-{}-{}-symbols", self.version, self.triple)
    }

    /// The name of the symbols' archive, as `cargo xtask dist` names it:
    /// a `.zip` on Windows, a `.tar.gz` elsewhere.
    fn symbols_archive(&self) -> String {
        let extension = match self.system {
            System::Linux => "tar.gz",
            System::Windows => "zip",
        };
        format!("{}.{extension}", self.symbols_stem())
    }
}

/// What a crash report says that `symbolicate` needs.
#[derive(Debug, PartialEq, Eq)]
struct Report {
    /// The build that wrote it.
    head: Head,
    /// Where the program's file started in memory.
    load_address: u64,
    /// The backtrace's frames, in order: each one's line in the report,
    /// counted from 0, and its address.
    frames: Vec<(usize, u64)>,
}

impl Report {
    /// Reads `text`, or says why it cannot be symbolicated.
    fn parse(text: &str) -> Result<Self, String> {
        let (head, loaded) = Head::parse(text)?;
        let load_address = loaded
            .strip_prefix("loaded at ")
            .and_then(|address| {
                if address == "an unknown address" {
                    return Some(Err(
                        "its program's load address is unknown, so its frames cannot be found \
                         in the program"
                            .to_string(),
                    ));
                }
                address
                    .strip_prefix("0x")
                    .and_then(|hex| u64::from_str_radix(hex, 16).ok())
                    .map(Ok)
            })
            .unwrap_or_else(|| {
                Err(format!(
                    "its `Program:` line ends in `{loaded}`, not a load address"
                ))
            })?;
        let lines: Vec<&str> = text.lines().collect();
        let start = lines
            .iter()
            .position(|line| *line == "Backtrace:")
            .ok_or("it has no `Backtrace:`")?;
        let frames: Vec<(usize, u64)> = lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .take_while(|(_, line)| !line.is_empty())
            .filter_map(|(index, line)| frame_address(line).map(|address| (index, address)))
            .collect();
        if frames.is_empty() {
            return Err(
                "its backtrace has no frame with an address: crash reports print them from \
                 roadmap task M11.9 on"
                    .to_string(),
            );
        }
        Ok(Self {
            head,
            load_address,
            frames,
        })
    }

    /// The offset in the program of each of the first [`MAX_FRAMES`]
    /// frames' call, with the frame's line in the report: its address less
    /// the load address, less one. A frame below the program's start has
    /// none.
    fn offsets(&self) -> Vec<(usize, u64)> {
        self.frames
            .iter()
            .take(MAX_FRAMES)
            .filter_map(|&(line, address)| {
                let offset = address.checked_sub(self.load_address)?.checked_sub(1)?;
                Some((line, offset))
            })
            .collect()
    }
}

/// The system and release target of `target`, a report's `<arch>-<os>`, or
/// why it cannot be read yet.
fn triple(target: &str) -> Result<(System, String), String> {
    match target.split_once('-') {
        Some((arch @ ("x86_64" | "aarch64"), "linux")) => {
            Ok((System::Linux, format!("{arch}-unknown-linux-gnu")))
        }
        Some((arch @ ("x86_64" | "aarch64"), "windows")) => {
            Ok((System::Windows, format!("{arch}-pc-windows-msvc")))
        }
        Some((_, "macos")) => Err(format!(
            "it is from macOS ({target}): reports from macOS are read from roadmap task M1.6 on"
        )),
        _ => Err(format!("no release is built for its target, `{target}`")),
    }
}

/// Whether a report from `system` can be read on the system `host`, as
/// `std::env::consts::OS` names it, or why not: one from Windows needs cdb,
/// which runs on Windows alone.
fn readable_here(system: System, host: &str) -> Result<(), String> {
    match system {
        System::Windows if host != "windows" => Err(
            "it is from Windows, whose frames are found with cdb, the console debugger of \
             Debugging Tools for Windows, which runs on Windows alone: run `symbolicate` there"
                .to_string(),
        ),
        System::Linux | System::Windows => Ok(()),
    }
}

/// Whether `name` is a file's name alone, with no folder.
fn is_file_name(name: &str) -> bool {
    Path::new(name).file_name().and_then(|file| file.to_str()) == Some(name)
}

/// Whether `version` has only the characters of a semantic version, such
/// as `0.5.0` or `1.0.0-rc.1+abc`: letters, digits, `.`, `+` and `-`. The
/// archive's name built from it is then one part of a path.
fn is_version(version: &str) -> bool {
    !version.is_empty()
        && version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'+' | b'-'))
}

/// The address of a frame of a full backtrace, as `   7:     0x5e48d24930cf
/// - name` gives it, or `None` if `line` is not such a frame.
fn frame_address(line: &str) -> Option<u64> {
    let (number, rest) = line.trim_start().split_once(':')?;
    number.parse::<u32>().ok()?;
    let (address, _name) = rest.trim_start().split_once(" - ")?;
    u64::from_str_radix(address.strip_prefix("0x")?, 16).ok()
}

/// Finds the symbols of the build `head` names in `symbols`, unpacks them
/// into `work`, and returns the archive's path and the folder it unpacked,
/// or says why it cannot.
fn find_symbols(symbols: &Path, head: &Head, work: &Path) -> Result<(PathBuf, PathBuf), String> {
    let archive = symbols.join(head.symbols_archive());
    if !archive.is_file() {
        return Err(format!(
            "there are no symbols for nadir {} on {}: `{}` is not there. Download it from \
             the release, or build it with `cargo xtask dist`",
            head.version,
            head.triple,
            archive.display()
        ));
    }
    let folder = unpack(&archive, head, work)?;
    Ok((archive, folder))
}

/// Unpacks `archive` into `work`, and returns the folder it unpacked, which
/// holds `head`'s program, or says why that is not there.
fn unpack(archive: &Path, head: &Head, work: &Path) -> Result<PathBuf, String> {
    let folder = work.join(head.symbols_stem());
    match fs::remove_dir_all(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("`{}` cannot be emptied: {error}", folder.display())),
    }
    site::make_dir(work).map_err(|error| error.to_string())?;
    // `-x` finds the archive's format itself: GNU tar reads gzip, and
    // Windows' bsdtar zip too.
    site::run(tar().arg("-xf").arg(archive).arg("-C").arg(work))
        .map_err(|error| error.to_string())?;
    if folder.join(&head.program).is_file() {
        Ok(folder)
    } else {
        Err(format!(
            "its program, `{}`, is not in `{}`",
            head.program,
            archive.display()
        ))
    }
}

/// The `tar` to run: on Windows the system's own, as `cargo xtask dist`
/// packs with, not the one first on the path, which can be Git's GNU tar,
/// which reads `C:\…` as a remote machine `C`.
fn tar() -> Command {
    if consts::OS == "windows" {
        let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        Command::new(Path::new(&system).join("System32").join("tar.exe"))
    } else {
        Command::new("tar")
    }
}

/// The first `bytes` bytes of the file at `path`, or fewer if it is
/// shorter: enough for its headers.
fn read_header(path: &Path, bytes: u64) -> Result<Vec<u8>, Error> {
    let read = |source| Error::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut header = Vec::new();
    File::open(path)
        .map_err(read)?
        .take(bytes)
        .read_to_end(&mut header)
        .map_err(read)?;
    Ok(header)
}

/// Whether `header`, a file's first bytes, is a position-independent ELF
/// program's (`ET_DYN`), or why not. The type is the header's `u16` at byte
/// 16, in the byte order of byte 5 (`elf(5)`).
fn position_independent(header: &[u8]) -> Result<(), String> {
    let Some(&[m0, m1, m2, m3, _, order, ..]) = header.get(..18) else {
        return Err("is too short to be an ELF file".to_string());
    };
    if [m0, m1, m2, m3] != *b"\x7fELF" {
        return Err("is not an ELF file".to_string());
    }
    let kind = [header[16], header[17]];
    let kind = match order {
        1 => u16::from_le_bytes(kind),
        2 => u16::from_be_bytes(kind),
        other => return Err(format!("has an unknown byte order ({other})")),
    };
    match kind {
        3 => Ok(()),
        2 => Err(
            "is not position-independent (ELF type EXEC), so its offsets from its load \
                  address are not its addresses"
                .to_string(),
        ),
        other => Err(format!("is not a program (ELF type {other})")),
    }
}

/// Prints `text`, the report, with what `addr2line` finds in `program` of
/// each of `report`'s frames below the frame's line. Returns how many
/// frames it found.
fn symbolicate(
    text: &str,
    report: &Report,
    program: &Path,
    out: &mut dyn Write,
) -> Result<usize, Error> {
    let offsets = report.offsets();
    let mut command = Command::new("addr2line");
    command
        .args(["-a", "-p", "-f", "-i", "-C", "-e"])
        .arg(program);
    command.args(offsets.iter().map(|(_, offset)| format!("{offset:#x}")));
    let printed = site::output(&mut command)?;
    let unexpected = |detail: String| Error::UnexpectedOutput {
        command: format!("addr2line -a -p -f -i -C -e {} …", program.display()),
        detail,
    };
    let entries = read_addr2line(&printed).map_err(unexpected)?;
    if entries.len() != offsets.len()
        || entries
            .iter()
            .zip(&offsets)
            .any(|((address, _), (_, offset))| address != offset)
    {
        return Err(unexpected(format!(
            "it gave {} addresses for the {} asked",
            entries.len(),
            offsets.len()
        )));
    }
    let found = entries
        .into_iter()
        .zip(&offsets)
        .filter_map(|((_, lines), &(line, _))| Some((line, lines?)));
    annotate(text, found, out)
}

/// Prints `text`, a report, line for line, and below the lines that
/// `found` names, counted from 0, what was found of their frames, each
/// indented by [`INDENT`] and [`printable_line`]. Returns how many of
/// `found`'s lines are in it.
fn annotate(
    text: &str,
    found: impl IntoIterator<Item = (usize, Vec<String>)>,
    out: &mut dyn Write,
) -> Result<usize, Error> {
    let mut found_at = vec![None; text.lines().count()];
    let mut count = 0;
    for (line, lines) in found {
        if let Some(slot) = found_at.get_mut(line) {
            *slot = Some(lines);
            count += 1;
        }
    }
    for (line, found) in text.lines().zip(found_at) {
        writeln!(out, "{line}").map_err(Error::Output)?;
        for found in found.iter().flatten() {
            writeln!(out, "{INDENT}{}", printable_line(found)).map_err(Error::Output)?;
        }
    }
    Ok(count)
}

/// One address of what `addr2line -a -p` printed, and what it found there:
/// the function, file and line, then each `(inlined by)` caller; or `None`
/// if it found nothing.
type Entry = (u64, Option<Vec<String>>);

/// Reads what `addr2line -a -p -f -i` printed: for each address, a line
/// `0x00000000000170ce: main::inner at src/main.rs:3`, then a line
/// ` (inlined by) main::main at src/main.rs:5` for each call inlined there;
/// `?? ??:0` where it found nothing.
fn read_addr2line(text: &str) -> Result<Vec<Entry>, String> {
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        if let Some(inlined) = line.strip_prefix(" (inlined by) ") {
            match entries.last_mut() {
                Some((_, Some(lines))) => lines.push(format!("(inlined by) {inlined}")),
                _ => return Err(format!("`{line}` follows no address it was found at")),
            }
            continue;
        }
        let address = line
            .split_once(": ")
            .and_then(|(address, found)| {
                let address = u64::from_str_radix(address.strip_prefix("0x")?, 16).ok()?;
                Some((address, found))
            })
            .ok_or_else(|| format!("`{line}` is not an address and what is there"))?;
        let (address, found) = address;
        let found = (found != NOT_FOUND).then(|| vec![found.to_string()]);
        entries.push((address, found));
    }
    Ok(entries)
}

/// Where a Windows program asks to be loaded, and how many bytes it takes
/// in memory, from its PE headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Image {
    /// The address it asks to be loaded at, where cdb puts it when it opens
    /// the program as a dump.
    base: u64,
    /// How many bytes it takes from there: a frame's offset past this is
    /// not in the program.
    size: u64,
}

impl Image {
    /// Reads `header`, the first bytes of a Windows program, or says why
    /// they are not a 64-bit program's (Microsoft's "PE Format"). The DOS
    /// header's `u32` at byte 60 says where the signature `PE\0\0` is. The
    /// COFF header's 20 bytes follow it, then the optional header, whose
    /// `u16` magic is `0x20b` for a 64-bit program (PE32+), with the address
    /// it asks for, a `u64` at its byte 24, and its size in memory, a `u32`
    /// at its byte 56. Every field is little-endian.
    fn read(header: &[u8]) -> Result<Self, String> {
        if header.get(..2) != Some(b"MZ".as_slice()) {
            return Err("is not a Windows program: it does not start with `MZ`".to_string());
        }
        let past = || "has its PE headers past where they are read".to_string();
        let pe = usize::try_from(u32_at(header, 60)).map_err(|_| past())?;
        let optional = pe.checked_add(24).ok_or_else(past)?;
        let fields = header
            .get(pe..)
            .and_then(|rest| rest.get(..24 + 60))
            .ok_or_else(past)?;
        if fields.get(..4) != Some(b"PE\0\0".as_slice()) {
            return Err("is not a Windows program: it has no `PE` signature".to_string());
        }
        let magic = header
            .get(optional..)
            .and_then(|rest| rest.first_chunk::<2>())
            .map_or(0, |&magic| u16::from_le_bytes(magic));
        if magic != 0x20b {
            return Err(format!(
                "is not a 64-bit Windows program (PE32+): its optional header's magic is \
                 {magic:#x}"
            ));
        }
        let base = fields
            .get(24 + 24..)
            .and_then(|rest| rest.first_chunk::<8>())
            .map_or(0, |&base| u64::from_le_bytes(base));
        let size = u32_at(fields, 24 + 56);
        Ok(Self {
            base,
            size: size.into(),
        })
    }
}

/// Where cdb is, for this machine's processor, as the Windows SDK installs
/// it with Debugging Tools for Windows, or why it is not there.
fn cdb() -> Result<PathBuf, String> {
    let arch = match consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("cdb is not built for this processor, {other}")),
    };
    let programs =
        std::env::var_os("ProgramFiles(x86)").unwrap_or_else(|| "C:\\Program Files (x86)".into());
    let cdb = Path::new(&programs)
        .join("Windows Kits")
        .join("10")
        .join("Debuggers")
        .join(arch)
        .join("cdb.exe");
    if cdb.is_file() {
        Ok(cdb)
    } else {
        Err(format!(
            "cdb, the console debugger of Debugging Tools for Windows, is not at `{}`: install \
             Debugging Tools for Windows, a feature of the Windows SDK",
            cdb.display()
        ))
    }
}

/// A run of cdb over the symbols unpacked into `symbols`, with its script
/// written into `work`.
struct Cdb<'a> {
    /// Where cdb is.
    cdb: &'a Path,
    /// The unpacked symbols: the programs and their PDBs.
    symbols: &'a Path,
    /// Where its script is written.
    work: &'a Path,
}

impl Cdb<'_> {
    /// Runs cdb over `file`, a dump or a program opened as one, with
    /// `script`, and returns what it printed ([`Cdb::command`]).
    fn run(&self, file: &Path, script: &str) -> Result<String, Error> {
        site::make_dir(self.work)?;
        let path = self.work.join("script.cdb");
        site::write(&path, script.as_bytes())?;
        site::output(&mut self.command(file, &path))
    }

    /// The command that runs cdb over `file` with the script at `script`.
    /// Its symbol path and its image path are the symbols' folder alone:
    /// not Microsoft's symbol server, and not the paths the environment
    /// sets. `-sicv` has it ignore the path to its PDB that a program's
    /// headers give, which a dump's modules copy: a dump names any path,
    /// such as a share's (`\\host\share\game.pdb`), which Windows would
    /// connect to, signing in as the user. So it reads nothing but
    /// the symbols, and downloads nothing. `-lines` has it read files and
    /// lines.
    fn command(&self, file: &Path, script: &Path) -> Command {
        let mut command = Command::new(self.cdb);
        for variable in [
            "_NT_SYMBOL_PATH",
            "_NT_ALT_SYMBOL_PATH",
            "_NT_EXECUTABLE_IMAGE_PATH",
            "_NT_SOURCE_PATH",
        ] {
            command.env_remove(variable);
        }
        command
            .arg("-lines")
            .arg("-sicv")
            .arg("-y")
            .arg(self.symbols)
            .arg("-i")
            .arg(self.symbols)
            .arg("-z")
            .arg(file)
            .arg("-cf")
            .arg(script);
        command
    }

    /// Prints `text`, a report from Windows, with what cdb finds in
    /// `program`, opened as a dump at `image`'s base, of each of `report`'s
    /// frames below the frame's line. Returns how many frames it found.
    fn frames(
        &self,
        text: &str,
        report: &Report,
        program: &Path,
        image: Image,
        out: &mut dyn Write,
    ) -> Result<usize, Error> {
        let asked: Vec<(usize, u64)> = report
            .offsets()
            .into_iter()
            .filter(|&(_, offset)| offset < image.size)
            .filter_map(|(line, offset)| Some((line, image.base.checked_add(offset)?)))
            .collect();
        let printed = self.run(program, &frames_script(&asked))?;
        let found =
            read_cdb_frames(&printed, asked.len()).map_err(|detail| Error::UnexpectedOutput {
                command: format!("cdb -z {} -cf …", program.display()),
                detail,
            })?;
        let found = asked
            .iter()
            .zip(found)
            .filter_map(|(&(line, _), found)| Some((line, vec![found?])));
        annotate(text, found, out)
    }

    /// Prints `comment`, the dump's, then what cdb says of the crash in
    /// `dump` ([`DUMP_SCRIPT`]). Returns how many frames of the stack have
    /// a file and line.
    fn dump(&self, dump: &Path, comment: &str, out: &mut dyn Write) -> Result<usize, Error> {
        let printed = self.run(dump, DUMP_SCRIPT)?;
        let said = read_cdb_section(&printed).map_err(|detail| Error::UnexpectedOutput {
            command: format!("cdb -z {} -cf …", dump.display()),
            detail,
        })?;
        write_dump(comment, &said, out)
    }
}

/// Prints `comment`, a dump's, then `said`, what cdb says of the dump,
/// each line [`printable_line`]: it quotes the dump, its modules' names and
/// what its exception says. Returns how many of `said`'s lines end with a
/// file and line.
fn write_dump(comment: &str, said: &[&str], out: &mut dyn Write) -> Result<usize, Error> {
    writeln!(out, "{}\n", comment.trim_end()).map_err(Error::Output)?;
    for line in said {
        writeln!(out, "{}", printable_line(line)).map_err(Error::Output)?;
    }
    Ok(said.iter().filter(|line| has_source_line(line)).count())
}

/// The cdb script that asks for the symbol nearest each of `asked`'s
/// addresses, each after a [`FRAME_MARK`].
fn frames_script(asked: &[(usize, u64)]) -> String {
    let mut script = String::new();
    for (_, address) in asked {
        // Writing into a `String` cannot fail.
        let _ = writeln!(script, ".echo {FRAME_MARK}\nln {address:#x}");
    }
    let _ = writeln!(script, ".echo {END_MARK}\nq");
    script
}

/// Reads what cdb printed for [`frames_script`] of `asked` frames: for each,
/// the symbol nearest its address that `ln` printed after the frame's mark,
/// with the file and line it printed on the line before, or `None` where it
/// found none.
fn read_cdb_frames(text: &str, asked: usize) -> Result<Vec<Option<String>>, String> {
    let mut frames: Vec<Option<String>> = Vec::new();
    let mut previous = "";
    for line in text.lines().map(str::trim_end) {
        if line == FRAME_MARK {
            frames.push(None);
        } else if line == END_MARK {
            if frames.len() != asked {
                return Err(format!(
                    "it gave {} frames for the {asked} asked",
                    frames.len()
                ));
            }
            return Ok(frames);
        } else if let Some(slot @ None) = frames.last_mut() {
            *slot = nearest(previous, line);
        }
        previous = line;
    }
    Err(format!(
        "it did not reach the end of its script, `{END_MARK}`"
    ))
}

/// What `ln` says of the symbol nearest an address, as `symbol at
/// file:line`, or `symbol` where it has no line. `line` names the symbol,
/// as `(00007ff6`1a2b1200)   sandbox!sandbox::main+0x34   |
/// (00007ff6`1a2b1300)   sandbox!next`; `previous`, the line before it,
/// names the file and line where cdb has them ([`ln_source`]). `None` where
/// `line` names no symbol.
fn nearest(previous: &str, line: &str) -> Option<String> {
    let (_address, rest) = line.trim_start().strip_prefix('(')?.split_once(')')?;
    let symbol = rest.split('|').next()?.trim();
    if !symbol.contains('!') {
        return None;
    }
    Some(match ln_source(previous) {
        Some((file, line)) => format!("{symbol} at {file}:{line}"),
        None => symbol.to_string(),
    })
}

/// The file and line that a line of `ln` names, `C:\src\main.rs(120)`, which
/// cdb prints above the symbol, followed by how far past the start of the
/// line's code the address is, `+0x4`, unless it is at the start. `None`
/// for any other line.
fn ln_source(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    let line = match line.rsplit_once("+0x") {
        Some((source, offset))
            if !offset.is_empty() && offset.bytes().all(|byte| byte.is_ascii_hexdigit()) =>
        {
            source
        }
        _ => line,
    };
    // A folder's name may hold parentheses: the line's are the last.
    let (file, number) = line.strip_suffix(')')?.rsplit_once('(')?;
    let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    (!file.is_empty() && is_number).then_some((file, number))
}

/// The lines cdb printed for [`DUMP_SCRIPT`], between its marks, without
/// the line that echoes the command of the last mark.
fn read_cdb_section(text: &str) -> Result<Vec<&str>, String> {
    let mut lines = text.lines().map(str::trim_end);
    if !lines.any(|line| line == BEGIN_MARK) {
        return Err(format!("it did not run its script: no `{BEGIN_MARK}`"));
    }
    let mut said = Vec::new();
    for line in lines {
        if line == END_MARK {
            return Ok(said);
        }
        if !line.ends_with(&format!(".echo {END_MARK}")) {
            said.push(line);
        }
    }
    Err(format!(
        "it did not reach the end of its script, `{END_MARK}`"
    ))
}

/// Whether `line`, of `kn`, ends with its frame's file and line, as
/// `sandbox!sandbox::main+0x12 [C:\src\main.rs @ 1000]`.
fn has_source_line(line: &str) -> bool {
    line.trim_end()
        .strip_suffix(']')
        .and_then(|rest| rest.rsplit_once(" ["))
        .is_some_and(|(_, source)| source.contains(" @ "))
}

#[cfg(test)]
mod tests {
    use std::backtrace::Backtrace;
    use std::env;
    use std::process;

    use super::*;

    /// A report as the engine writes it, cut short: a frame of the program,
    /// one of a library (libc's) and one below the program, then a log
    /// record that looks like a frame but is past the backtrace.
    const REPORT: &str = "\
Nadir crash report

Game:    Sandbox, by Nadir
Engine:  nadir_engine 0.5.0, build unknown, release
Time:    2026-12-06T19:13:43.913Z
System:  Pop!_OS 24.04 LTS (Linux 7.2.15-76070215-generic, x86_64)
GPU:     llvmpipe, by Mesa; OpenGL 4.5
Thread:  main
Program: sandbox, x86_64-linux, loaded at 0x5e48d247c000

The panic, at games/sandbox/src/main.rs:120:9:
a panic, asked for with --debug-panic

Backtrace:
   0:     0x5e48d24930cf - sandbox[9709fde24f18f7b2]::debug_panic
   1:     0x7ddeb1c2a1ca - <unknown>
   2:     0x1000 - <unknown>
  3:                0x0 - <unknown>

The log's last record:
   4:     0x5e48d24930cf - not a frame
";

    /// The report's `Program:` line set to `program`.
    fn with_program(program: &str) -> String {
        REPORT.replace("sandbox, x86_64-linux, loaded at 0x5e48d247c000", program)
    }

    #[test]
    fn a_report_reads_as_its_version_program_and_frames() {
        let report = Report::parse(REPORT).expect("a report");
        assert_eq!(
            report,
            Report {
                head: Head {
                    version: "0.5.0".to_string(),
                    system: System::Linux,
                    triple: "x86_64-unknown-linux-gnu".to_string(),
                    program: "sandbox".to_string(),
                },
                load_address: 0x5e48_d247_c000,
                frames: vec![
                    (14, 0x5e48_d249_30cf),
                    (15, 0x7dde_b1c2_a1ca),
                    (16, 0x1000),
                    (17, 0),
                ],
            }
        );
        assert_eq!(
            report.head.symbols_stem(),
            "nadir-0.5.0-x86_64-unknown-linux-gnu-symbols"
        );
        assert_eq!(
            report.head.symbols_archive(),
            "nadir-0.5.0-x86_64-unknown-linux-gnu-symbols.tar.gz"
        );
        // The program's frame, one byte back, and the library's, far past
        // the program's end; none below the program's start.
        assert_eq!(report.offsets(), [(14, 0x1_70ce), (15, 0x1f95_df7a_e1c9)]);
    }

    #[test]
    fn aarch64_reports_are_read_too() {
        let report = Report::parse(&with_program(
            "game, aarch64-linux, loaded at 0xaaaad0000000",
        ))
        .expect("a report");
        assert_eq!(report.head.triple, "aarch64-unknown-linux-gnu");
        assert_eq!(report.head.program, "game");
        assert_eq!(report.load_address, 0xaaaa_d000_0000);
    }

    /// A report from Windows reads as one, whose symbols are in a `.zip`.
    #[test]
    fn windows_reports_are_read_too() {
        for (target, triple) in [
            ("x86_64-windows", "x86_64-pc-windows-msvc"),
            ("aarch64-windows", "aarch64-pc-windows-msvc"),
        ] {
            let report = Report::parse(&with_program(&format!(
                "sandbox.exe, {target}, loaded at 0x7ff61a2b0000"
            )))
            .expect("a report");
            assert_eq!(
                report.head,
                Head {
                    version: "0.5.0".to_string(),
                    system: System::Windows,
                    triple: triple.to_string(),
                    program: "sandbox.exe".to_string(),
                }
            );
            assert_eq!(report.load_address, 0x7ff6_1a2b_0000);
            assert_eq!(
                report.head.symbols_archive(),
                format!("nadir-0.5.0-{triple}-symbols.zip")
            );
        }
    }

    /// Reports from Windows need cdb, so they are read on Windows alone;
    /// Linux's anywhere `addr2line` is.
    #[test]
    fn reports_from_windows_are_read_on_windows_alone() {
        let elsewhere = Err(
            "it is from Windows, whose frames are found with cdb, the console debugger of \
             Debugging Tools for Windows, which runs on Windows alone: run `symbolicate` there"
                .to_string(),
        );
        assert_eq!(readable_here(System::Windows, "windows"), Ok(()));
        assert_eq!(readable_here(System::Windows, "linux"), elsewhere);
        assert_eq!(readable_here(System::Windows, "macos"), elsewhere);
        for host in ["linux", "windows", "macos"] {
            assert_eq!(readable_here(System::Linux, host), Ok(()), "{host}");
        }
    }

    #[test]
    fn a_version_that_could_leave_the_work_folder_is_refused() {
        for version in [
            "a/../../victim",
            "0.5.0/..",
            "..\\..\\victim",
            "x;\\\\evil.example\\s",
            "0.5.0 \u{1b}[2K",
        ] {
            let report = REPORT.replace("nadir_engine 0.5.0,", &format!("nadir_engine {version},"));
            assert_eq!(
                Report::parse(&report).map(|_| ()),
                Err(format!(
                    "its `Engine:` line gives the version {version:?}, which is not a release's: \
                     a version has only letters, digits, `.`, `+` and `-`"
                )),
                "{version}"
            );
        }
        // Every version a release can have.
        for version in [
            "0.5.0",
            "1.0.0-rc.1",
            "1.0.0+build.7",
            "1.2.3-alpha-2+abc.def",
        ] {
            let report = REPORT.replace("nadir_engine 0.5.0,", &format!("nadir_engine {version},"));
            let head = Report::parse(&report).expect("a release's version").head;
            assert_eq!(head.version, version);
            assert_eq!(
                head.symbols_stem(),
                format!("nadir-{version}-x86_64-unknown-linux-gnu-symbols")
            );
        }
    }

    #[test]
    fn reports_that_cannot_be_read_say_why() {
        let program = |line: &str| Report::parse(&with_program(line));
        for (report, why) in [
            (
                Report::parse("a note"),
                "it has no `Engine:` line, so it is not a Nadir crash report".to_string(),
            ),
            (
                Report::parse(&REPORT.replace("nadir_engine 0.5.0,", "nadir_engine ,")),
                "its `Engine:` line, `nadir_engine , build unknown, release`, gives no version"
                    .to_string(),
            ),
            (
                Report::parse(&REPORT.replace("Program:", "Programme:")),
                "it has no `Program:` line: crash reports have one from roadmap task M11.9 on"
                    .to_string(),
            ),
            (
                program("sandbox.exe, riscv64-windows, loaded at 0x1000"),
                "no release is built for its target, `riscv64-windows`".to_string(),
            ),
            (
                program("sandbox.exe, x86_64-windows, loaded at an unknown address"),
                "its program's load address is unknown, so its frames cannot be found in the \
                 program"
                    .to_string(),
            ),
            (
                program("sandbox, aarch64-macos, loaded at an unknown address"),
                "it is from macOS (aarch64-macos): reports from macOS are read from roadmap \
                 task M1.6 on"
                    .to_string(),
            ),
            (
                program("sandbox, riscv64-linux, loaded at 0x1000"),
                "no release is built for its target, `riscv64-linux`".to_string(),
            ),
            (
                program("sandbox, linux, loaded at 0x1000"),
                "no release is built for its target, `linux`".to_string(),
            ),
            (
                program("x86_64-linux, loaded at 0x1000"),
                "its `Program:` line, `x86_64-linux, loaded at 0x1000`, is not a name, a target \
                 and a load address"
                    .to_string(),
            ),
            (
                program("sandbox, x86_64-linux, loaded at an unknown address"),
                "its program's load address is unknown, so its frames cannot be found in the \
                 program"
                    .to_string(),
            ),
            (
                program("sandbox, x86_64-linux, loaded at 5e48d247c000"),
                "its `Program:` line ends in `loaded at 5e48d247c000`, not a load address"
                    .to_string(),
            ),
            (
                program("sandbox, x86_64-linux, at 0x5e48d247c000"),
                "its `Program:` line ends in `at 0x5e48d247c000`, not a load address".to_string(),
            ),
            (
                Report::parse(&REPORT.replace("Backtrace:", "Frames:")),
                "it has no `Backtrace:`".to_string(),
            ),
            (
                Report::parse(&REPORT.replace(
                    "   0:     0x5e48d24930cf - sandbox[9709fde24f18f7b2]::debug_panic\n   \
                     1:     0x7ddeb1c2a1ca - <unknown>\n   \
                     2:     0x1000 - <unknown>\n  \
                     3:                0x0 - <unknown>\n",
                    "   0: sandbox::debug_panic\n",
                )),
                "its backtrace has no frame with an address: crash reports print them from \
                 roadmap task M11.9 on"
                    .to_string(),
            ),
        ] {
            assert_eq!(report, Err(why));
        }
        for name in [UNKNOWN_PROGRAM, "../sandbox", "games/sandbox", "", ".."] {
            assert_eq!(
                program(&format!("{name}, x86_64-linux, loaded at 0x1000")),
                Err(format!(
                    "its `Program:` line does not name a program's file: `{name}`"
                )),
                "{name}"
            );
        }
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
            "   7:     0x5e48",
            "                               at src/main.rs:3:58",
            "",
        ] {
            assert_eq!(frame_address(line), None, "{line}");
        }
    }

    #[test]
    fn only_a_position_independent_elf_program_is_read() {
        let header = |order: u8, kind: [u8; 2]| {
            let mut header = vec![0; 64];
            header[..4].copy_from_slice(b"\x7fELF");
            header[5] = order;
            header[16..18].copy_from_slice(&kind);
            header
        };
        assert_eq!(position_independent(&header(1, [3, 0])), Ok(()));
        assert_eq!(position_independent(&header(2, [0, 3])), Ok(()));
        assert_eq!(
            position_independent(&header(1, [2, 0])),
            Err(
                "is not position-independent (ELF type EXEC), so its offsets from its load \
                 address are not its addresses"
                    .to_string()
            )
        );
        assert_eq!(
            position_independent(&header(1, [1, 0])),
            Err("is not a program (ELF type 1)".to_string())
        );
        assert_eq!(
            position_independent(&header(3, [3, 0])),
            Err("has an unknown byte order (3)".to_string())
        );
        assert_eq!(
            position_independent(b"#!/bin/sh\necho not a program\n"),
            Err("is not an ELF file".to_string())
        );
        assert_eq!(
            position_independent(&header(1, [3, 0])[..17]),
            Err("is too short to be an ELF file".to_string())
        );
    }

    #[test]
    fn addr2line_s_lines_read_as_one_entry_an_address() {
        let printed = "\
0x00000000000170ce: main::inner at /src/main.rs:3
 (inlined by) main::outer at /src/main.rs:9
 (inlined by) main::main at /src/main.rs:5
0x0000000000000001: ?? ??:0
0x00000000000170ce: main::inner at ??:?
";
        assert_eq!(
            read_addr2line(printed),
            Ok(vec![
                (
                    0x1_70ce,
                    Some(vec![
                        "main::inner at /src/main.rs:3".to_string(),
                        "(inlined by) main::outer at /src/main.rs:9".to_string(),
                        "(inlined by) main::main at /src/main.rs:5".to_string(),
                    ])
                ),
                (1, None),
                (0x1_70ce, Some(vec!["main::inner at ??:?".to_string()])),
            ])
        );
        assert_eq!(read_addr2line(""), Ok(vec![]));
        assert_eq!(
            read_addr2line(" (inlined by) main::main at /src/main.rs:5\n"),
            Err(
                "` (inlined by) main::main at /src/main.rs:5` follows no address it was found at"
                    .to_string()
            )
        );
        assert_eq!(
            read_addr2line("0x1: ?? ??:0\n (inlined by) main::main at /src/main.rs:5\n"),
            Err(
                "` (inlined by) main::main at /src/main.rs:5` follows no address it was found at"
                    .to_string()
            )
        );
        for line in ["main::inner at /src/main.rs:3", "0xzz: main", "0x1 main"] {
            assert_eq!(
                read_addr2line(line),
                Err(format!("`{line}` is not an address and what is there")),
                "{line}"
            );
        }
    }

    /// A folder of the test's own, emptied.
    fn scratch(name: &str) -> PathBuf {
        let dir = env::temp_dir().join(format!("nadir-xtask-symbolicate-{name}-{}", process::id()));
        // Left by a run that failed.
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("make the folder");
        dir
    }

    /// The symbols of a release are unpacked, and its program found by name;
    /// a program the archive lacks is said to be missing.
    #[test]
    fn the_program_is_unpacked_from_its_symbols_archive() {
        let dir = scratch("unpack");
        let report = Report::parse(REPORT).expect("a report");
        let stem = report.head.symbols_stem();
        fs::create_dir_all(dir.join("pack").join(&stem)).expect("make the archive's folder");
        fs::write(dir.join("pack").join(&stem).join("sandbox"), "the program")
            .expect("write the program");
        let archive = dir.join(format!("{stem}.tar.gz"));
        site::run(
            tar()
                .arg("-czf")
                .arg(&archive)
                .arg("-C")
                .arg(dir.join("pack"))
                .arg(&stem),
        )
        .expect("pack the archive");
        let work = dir.join("work");
        // What an earlier run left goes.
        fs::create_dir_all(work.join(&stem)).expect("make an earlier folder");
        fs::write(work.join(&stem).join("old"), "").expect("write an earlier file");

        let folder = unpack(&archive, &report.head, &work).expect("the program");
        assert_eq!(folder, work.join(&stem));
        assert_eq!(
            fs::read_to_string(folder.join("sandbox")).expect("read"),
            "the program"
        );
        assert!(!work.join(&stem).join("old").exists());

        let game =
            Report::parse(&with_program("game, x86_64-linux, loaded at 0x1000")).expect("a report");
        assert_eq!(
            unpack(&archive, &game.head, &work),
            Err(format!(
                "its program, `game`, is not in `{}`",
                archive.display()
            ))
        );
        fs::remove_dir_all(&dir).expect("remove the test folder");
    }

    #[test]
    fn symbolicate_takes_one_report_and_where_the_symbols_are() {
        let root = scratch("usage");
        let run = |args: &[&str]| {
            let args = Args::new(args.iter().copied());
            command(args, &root, &mut Vec::new())
        };
        for (args, why) in [
            (
                &[][..],
                "`symbolicate` takes one crash report and `--symbols DIR`, but got 0 other \
                 arguments",
            ),
            (
                &["a.txt", "b.txt"][..],
                "`symbolicate` takes one crash report and `--symbols DIR`, but got 2 other \
                 arguments",
            ),
        ] {
            match run(args) {
                Err(Error::Usage(message)) => assert_eq!(message, why),
                other => panic!("{args:?}: {other:?}"),
            }
        }
        // A report with no symbols beside it.
        let report = root.join("report.txt");
        fs::write(&report, REPORT).expect("write the report");
        let symbols = root.join("symbols");
        match run(&[
            &report.to_string_lossy(),
            "--symbols",
            &symbols.to_string_lossy(),
        ]) {
            Err(Error::Symbolicate { path, detail }) => {
                assert_eq!(path, report);
                assert_eq!(
                    detail,
                    format!(
                        "there are no symbols for nadir 0.5.0 on x86_64-unknown-linux-gnu: `{}` \
                         is not there. Download it from the release, or build it with `cargo \
                         xtask dist`",
                        symbols
                            .join("nadir-0.5.0-x86_64-unknown-linux-gnu-symbols.tar.gz")
                            .display()
                    )
                );
            }
            other => panic!("{other:?}"),
        }
        // A report and a dump from Windows: refused away from Windows, and
        // looked for in a `.zip` there.
        let windows = root.join("windows.txt");
        fs::write(
            &windows,
            with_program("sandbox.exe, x86_64-windows, loaded at 0x7ff61a2b0000"),
        )
        .expect("write the report");
        let dump = root.join("crash.dmp");
        fs::write(&dump, minidump(&[(COMMENT_STREAM_W, &utf16(DUMP_COMMENT))]))
            .expect("write the dump");
        for path in [&windows, &dump] {
            match run(&[
                &path.to_string_lossy(),
                "--symbols",
                &symbols.to_string_lossy(),
            ]) {
                Err(Error::Symbolicate {
                    path: refused,
                    detail,
                }) => {
                    assert_eq!(&refused, path);
                    let wanted = if consts::OS == "windows" {
                        format!(
                            "there are no symbols for nadir 0.5.0 on x86_64-pc-windows-msvc: `{}` \
                             is not there. Download it from the release, or build it with `cargo \
                             xtask dist`",
                            symbols
                                .join("nadir-0.5.0-x86_64-pc-windows-msvc-symbols.zip")
                                .display()
                        )
                    } else {
                        readable_here(System::Windows, consts::OS).expect_err("refused")
                    };
                    assert_eq!(detail, wanted);
                }
                other => panic!("{}: {other:?}", path.display()),
            }
        }
        // A dump whose comment names Linux, which writes none.
        fs::write(
            &dump,
            minidump(&[(
                COMMENT_STREAM_W,
                &utf16(&DUMP_COMMENT.replace("x86_64-windows", "x86_64-linux")),
            )]),
        )
        .expect("write the dump");
        match run(&[&dump.to_string_lossy()]) {
            Err(Error::Symbolicate { detail, .. }) => assert_eq!(
                detail,
                "it is a minidump, which only Windows writes, but its `Program:` line names \
                 x86_64-unknown-linux-gnu"
            ),
            other => panic!("{other:?}"),
        }
        fs::remove_dir_all(&root).expect("remove the test folder");
    }

    /// A comment as the engine writes it into a dump.
    const DUMP_COMMENT: &str = "\
Nadir crash dump

Game:    Sandbox, by Nadir
Engine:  nadir_engine 0.5.0, build unknown, release
Time:    2026-12-07T19:13:43.913Z
System:  Windows 11 (10.0.26100, x86_64)
GPU:     an unknown GPU
Program: sandbox.exe, x86_64-windows, loaded at 0x7ff61a2b0000
";

    /// `text` in UTF-16, little-endian, ending with a NUL, as the engine
    /// writes a dump's comment.
    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain([0])
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    /// A minidump of `streams`, each a type and its bytes: the header, the
    /// directory, then each stream's bytes, in order.
    fn minidump(streams: &[(u32, &[u8])]) -> Vec<u8> {
        let count = u32::try_from(streams.len()).expect("few streams");
        let mut dump = Vec::new();
        dump.extend(MINIDUMP_SIGNATURE);
        dump.extend((0x0005_0000 | MINIDUMP_VERSION).to_le_bytes());
        dump.extend(count.to_le_bytes());
        // The directory starts past the header's 32 bytes.
        dump.extend(32_u32.to_le_bytes());
        dump.extend([0; 16]);
        let mut start = 32 + 12 * count;
        for (kind, bytes) in streams {
            let size = u32::try_from(bytes.len()).expect("a small stream");
            dump.extend(kind.to_le_bytes());
            dump.extend(size.to_le_bytes());
            dump.extend(start.to_le_bytes());
            start += size;
        }
        for (_, bytes) in streams {
            dump.extend(*bytes);
        }
        dump
    }

    /// The comment of `dump`, read as `symbolicate` reads it.
    fn comment(dump: &[u8]) -> Result<String, String> {
        dump_comment(&mut io::Cursor::new(dump))
    }

    #[test]
    fn a_dump_s_comment_is_read_from_its_stream() {
        let thread_list: &[u8] = &[1, 2, 3, 4];
        let dump = minidump(&[(3, thread_list), (COMMENT_STREAM_W, &utf16(DUMP_COMMENT))]);
        assert_eq!(comment(&dump), Ok(DUMP_COMMENT.to_string()));
        let head = Head::parse(DUMP_COMMENT).expect("a head").0;
        assert_eq!(
            head,
            Head {
                version: "0.5.0".to_string(),
                system: System::Windows,
                triple: "x86_64-pc-windows-msvc".to_string(),
                program: "sandbox.exe".to_string(),
            }
        );
        // Text that is not UTF-16 is replaced, and every NUL at the end goes.
        let damaged = [0x41, 0, 0x00, 0xd8, 0x42, 0, 0, 0, 0, 0];
        assert_eq!(
            comment(&minidump(&[(COMMENT_STREAM_W, &damaged)])),
            Ok("A\u{fffd}B".to_string())
        );
        assert_eq!(
            comment(&minidump(&[(COMMENT_STREAM_W, &[])])),
            Ok(String::new())
        );
    }

    #[test]
    fn a_dump_that_cannot_be_read_says_why() {
        let good = minidump(&[(COMMENT_STREAM_W, &utf16("a"))]);
        let with = |at: usize, bytes: &[u8]| {
            let mut dump = good.clone();
            dump[at..at + bytes.len()].copy_from_slice(bytes);
            dump
        };
        for (dump, why) in [
            (
                b"MDM".to_vec(),
                "it is cut short: 16 bytes from byte 0 are not all there".to_string(),
            ),
            (with(0, b"MDMX"), "it is not a minidump".to_string()),
            (
                with(4, &0x0005_a792_u32.to_le_bytes()),
                "it is a minidump of an unknown version (0x5a792)".to_string(),
            ),
            (
                with(8, &4097_u32.to_le_bytes()),
                "its directory claims 4097 streams, more than the 4096 read".to_string(),
            ),
            (
                with(8, &2_u32.to_le_bytes()),
                "it is cut short: 24 bytes from byte 32 are not all there".to_string(),
            ),
            (
                with(12, &u32::MAX.to_le_bytes()),
                "it is cut short: 12 bytes from byte 4294967295 are not all there".to_string(),
            ),
            (
                with(32, &3_u32.to_le_bytes()),
                "it has no comment, so the engine did not write it".to_string(),
            ),
            (
                with(36, &65_538_u32.to_le_bytes()),
                "its comment is 65538 bytes, more than the 65536 read".to_string(),
            ),
            (
                with(36, &3_u32.to_le_bytes()),
                "its comment is 3 bytes, an odd number, so it is not UTF-16".to_string(),
            ),
            (
                with(40, &1000_u32.to_le_bytes()),
                "it is cut short: 4 bytes from byte 1000 are not all there".to_string(),
            ),
            (
                good[..good.len() - 1].to_vec(),
                "it is cut short: 4 bytes from byte 44 are not all there".to_string(),
            ),
        ] {
            assert_eq!(comment(&dump), Err(why));
        }
        // No streams at all.
        assert_eq!(
            comment(&minidump(&[])),
            Err("it has no comment, so the engine did not write it".to_string())
        );
    }

    /// A file that starts as a minidump is read as one; any other, as a
    /// report's text, whatever its name.
    #[test]
    fn a_dump_is_told_from_a_report_by_its_signature() {
        let dir = scratch("input");
        let dump = dir.join("report.txt");
        fs::write(&dump, minidump(&[(COMMENT_STREAM_W, &utf16("the head"))]))
            .expect("write the dump");
        assert_eq!(
            read_input(&dump).expect("read"),
            Input::Dump("the head".to_string())
        );
        let report = dir.join("crash.dmp");
        fs::write(&report, b"MDM\xffnot quite").expect("write the report");
        assert_eq!(
            read_input(&report).expect("read"),
            Input::Report {
                text: "MDM\u{fffd}not quite".to_string(),
                cut: false
            }
        );
        let damaged = dir.join("damaged.dmp");
        fs::write(&damaged, b"MDMP").expect("write the dump");
        match read_input(&damaged) {
            Err(Error::Symbolicate { path, detail }) => {
                assert_eq!(path, damaged);
                assert_eq!(
                    detail,
                    "it is cut short: 16 bytes from byte 0 are not all there"
                );
            }
            other => panic!("{other:?}"),
        }
        fs::write(&report, "").expect("write the report");
        assert_eq!(
            read_input(&report).expect("read"),
            Input::Report {
                text: String::new(),
                cut: false
            }
        );
        fs::remove_dir_all(&dir).expect("remove the test folder");
    }

    /// A report is read to 1 MiB, and one longer is cut there, which
    /// `symbolicate` says after its summary.
    #[test]
    fn a_report_of_1_mib_is_read_whole_and_a_longer_one_cut() {
        let dir = scratch("long");
        let most = usize::try_from(MAX_REPORT_BYTES).expect("a usize");
        assert_eq!(most, 1024 * 1024);
        let report = dir.join("report.txt");
        fs::write(&report, "x".repeat(most)).expect("write the report");
        assert_eq!(
            read_input(&report).expect("read"),
            Input::Report {
                text: "x".repeat(most),
                cut: false
            }
        );
        fs::write(&report, "x".repeat(most + 1)).expect("write the report");
        assert_eq!(
            read_input(&report).expect("read"),
            Input::Report {
                text: "x".repeat(most),
                cut: true
            }
        );
        assert_eq!(
            notes(Some(4), true),
            ["symbolicate: only the first 1 MiB of the report was read"]
        );
        assert_eq!(notes(Some(4), false), Vec::<String>::new());
        assert_eq!(notes(None, false), Vec::<String>::new());
        fs::remove_dir_all(&dir).expect("remove the test folder");
    }

    /// Of a backtrace of more than 1,024 frames, the first 1,024 are looked
    /// up, and `symbolicate` says so after its summary.
    #[test]
    fn only_the_first_1024_frames_are_looked_up() {
        assert_eq!(MAX_FRAMES, 1024);
        let (head, _) = REPORT.split_once("Backtrace:\n").expect("a backtrace");
        let frames: String = (0..=0x400_u64)
            .map(|n| format!("{n:4}:     {:#x} - f\n", 0x5e48_d247_d000 + n))
            .collect();
        let report = Report::parse(&format!(
            "{head}Backtrace:\n{frames}\nThe log's last record:\n"
        ))
        .expect("a report");
        assert_eq!(report.frames.len(), 1025);
        let offsets = report.offsets();
        assert_eq!(offsets.len(), 1024);
        // Frame n is on line 14 + n, at 0x1000 + n in the program.
        assert_eq!(offsets.first(), Some(&(14, 0xfff)));
        assert_eq!(offsets.last(), Some(&(14 + 1023, 0x1000 + 1022)));
        assert_eq!(
            notes(Some(1025), false),
            [
                "symbolicate: only the first 1024 of the 1025 frames were looked up; the rest \
                 are as the report gives them"
            ]
        );
        assert_eq!(notes(Some(1024), false), Vec::<String>::new());
        assert_eq!(notes(Some(1025), true).len(), 2);
    }

    /// No control character reaches the terminal, but a tab: not from the
    /// report, the dump's comment, what was found of a frame, or what cdb
    /// says of a dump.
    #[test]
    fn control_characters_are_escaped_before_anything_is_printed() {
        // An escape sequence that sets the terminal's title, then a bell, a
        // lone carriage return, DEL and the C1 control CSI.
        assert_eq!(
            printable("a\tb\u{1b}]0;title\u{7}\r\nc\u{9b}2J\u{7f}\nd\re\n"),
            "a\tb\\u{1b}]0;title\\u{7}\nc\\u{9b}2J\\u{7f}\nd\\u{d}e"
        );
        let dir = scratch("control");
        let report = dir.join("report.txt");
        fs::write(&report, "it broke\u{1b}[2J\r\n").expect("write the report");
        assert_eq!(
            read_input(&report).expect("read"),
            Input::Report {
                text: "it broke\\u{1b}[2J".to_string(),
                cut: false
            }
        );
        let dump = dir.join("crash.dmp");
        fs::write(
            &dump,
            minidump(&[(COMMENT_STREAM_W, &utf16("the head\u{1b}[2J"))]),
        )
        .expect("write the dump");
        assert_eq!(
            read_input(&dump).expect("read"),
            Input::Dump("the head\\u{1b}[2J".to_string())
        );
        let mut out = Vec::new();
        let found = annotate(
            "a\nb",
            [(0, vec!["f\u{1b}[2J at x.rs:1".to_string()])],
            &mut out,
        )
        .expect("printed");
        assert_eq!(found, 1);
        assert_eq!(
            String::from_utf8(out).expect("UTF-8"),
            format!("a\n{INDENT}f\\u{{1b}}[2J at x.rs:1\nb\n")
        );
        let mut out = Vec::new();
        let found = write_dump(
            "the head\n",
            &["sandbox!f+0x1 [C:\\src\\main.rs @ 1]", "a\u{1b}[2Jb"],
            &mut out,
        )
        .expect("printed");
        assert_eq!(found, 1);
        assert_eq!(
            String::from_utf8(out).expect("UTF-8"),
            "the head\n\nsandbox!f+0x1 [C:\\src\\main.rs @ 1]\na\\u{1b}[2Jb\n"
        );
        fs::remove_dir_all(&dir).expect("remove the test folder");
    }

    /// A panic's message can hold any text, but the engine indents its
    /// lines: a `Backtrace:` line in it is not the backtrace's.
    #[test]
    fn a_message_s_backtrace_line_is_not_the_backtrace() {
        let report = REPORT.replace(
            "a panic, asked for with --debug-panic\n",
            "  a panic\n  Backtrace:\n     0:     0x41414141 - not a frame\n",
        );
        let parsed = Report::parse(&report).expect("a report");
        assert_eq!(
            parsed.frames,
            [
                (16, 0x5e48_d249_30cf),
                (17, 0x7dde_b1c2_a1ca),
                (18, 0x1000),
                (19, 0)
            ]
        );
    }

    /// cdb reads the symbols' folder alone: not the paths of the
    /// environment, nor the path to a PDB that a dump's modules name.
    #[test]
    fn cdb_ignores_the_pdb_paths_that_a_dump_names() {
        let run = Cdb {
            cdb: Path::new("cdb.exe"),
            symbols: Path::new("symbols"),
            work: Path::new("work"),
        };
        let command = run.command(Path::new("crash.dmp"), Path::new("work/script.cdb"));
        assert_eq!(command.get_program(), "cdb.exe");
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [
                "-lines",
                "-sicv",
                "-y",
                "symbols",
                "-i",
                "symbols",
                "-z",
                "crash.dmp",
                "-cf",
                "work/script.cdb"
            ]
        );
        let mut removed: Vec<_> = command
            .get_envs()
            .map(|(name, value)| (name, value.is_none()))
            .collect();
        removed.sort();
        assert_eq!(
            removed,
            [
                ("_NT_ALT_SYMBOL_PATH".as_ref(), true),
                ("_NT_EXECUTABLE_IMAGE_PATH".as_ref(), true),
                ("_NT_SOURCE_PATH".as_ref(), true),
                ("_NT_SYMBOL_PATH".as_ref(), true)
            ]
        );
    }

    /// The first bytes of a 64-bit Windows program that asks for `base` and
    /// takes `size` bytes, with its PE signature at byte `pe`.
    fn pe_header(pe: usize, magic: u16, base: u64, size: u32) -> Vec<u8> {
        let mut header = vec![0; 1024];
        header[..2].copy_from_slice(b"MZ");
        header[60..64].copy_from_slice(&u32::try_from(pe).expect("small").to_le_bytes());
        header[pe..pe + 4].copy_from_slice(b"PE\0\0");
        let optional = pe + 24;
        header[optional..optional + 2].copy_from_slice(&magic.to_le_bytes());
        header[optional + 24..optional + 32].copy_from_slice(&base.to_le_bytes());
        header[optional + 56..optional + 60].copy_from_slice(&size.to_le_bytes());
        header
    }

    #[test]
    fn a_windows_program_s_base_and_size_are_read_from_its_headers() {
        assert_eq!(
            Image::read(&pe_header(0x80, 0x20b, 0x1_4000_0000, 0x2_3000)),
            Ok(Image {
                base: 0x1_4000_0000,
                size: 0x2_3000,
            })
        );
        // Its headers end on the last byte read.
        let last = pe_header(1024 - 84, 0x20b, 0x1000, 1);
        assert_eq!(
            Image::read(&last),
            Ok(Image {
                base: 0x1000,
                size: 1
            })
        );
        for (header, why) in [
            (
                b"\x7fELF".to_vec(),
                "is not a Windows program: it does not start with `MZ`",
            ),
            (
                b"M".to_vec(),
                "is not a Windows program: it does not start with `MZ`",
            ),
            (
                b"MZ".to_vec(),
                "has its PE headers past where they are read",
            ),
            (
                last[..last.len() - 1].to_vec(),
                "has its PE headers past where they are read",
            ),
            (
                pe_header(0x80, 0x20b, 0, 0)
                    .into_iter()
                    .enumerate()
                    .map(|(at, byte)| if at == 0x80 { b'X' } else { byte })
                    .collect(),
                "is not a Windows program: it has no `PE` signature",
            ),
        ] {
            assert_eq!(Image::read(&header), Err(why.to_string()));
        }
        let mut far = pe_header(0x80, 0x20b, 0, 0);
        far[60..64].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            Image::read(&far),
            Err("has its PE headers past where they are read".to_string())
        );
        assert_eq!(
            Image::read(&pe_header(0x80, 0x10b, 0x40_0000, 0x1000)),
            Err(
                "is not a 64-bit Windows program (PE32+): its optional header's magic is 0x10b"
                    .to_string()
            )
        );
    }

    #[test]
    fn the_frames_script_asks_ln_of_each_address_between_marks() {
        assert_eq!(
            frames_script(&[(14, 0x1_4000_10cf), (15, 0x1_4000_2000)]),
            "\
.echo NADIR-SYMBOLICATE-FRAME
ln 0x1400010cf
.echo NADIR-SYMBOLICATE-FRAME
ln 0x140002000
.echo NADIR-SYMBOLICATE-END
q
"
        );
        assert_eq!(frames_script(&[]), ".echo NADIR-SYMBOLICATE-END\nq\n");
    }

    #[test]
    fn ln_s_lines_read_as_the_symbol_and_its_file_and_line() {
        let symbol = "(00000001`40001200)   sandbox!sandbox::debug_panic+0x34   \
                      |  (00000001`40001300)   sandbox!sandbox::count_ticks";
        let found = "sandbox!sandbox::debug_panic+0x34 at C:\\src\\main.rs:120";
        assert_eq!(
            nearest("C:\\src\\main.rs(120)+0x4", symbol),
            Some(found.to_string())
        );
        // At the start of the line's code, cdb gives no offset into it.
        assert_eq!(
            nearest("C:\\src\\main.rs(120)", symbol),
            Some(found.to_string())
        );
        // The line's number is in the last parentheses.
        assert_eq!(
            nearest("C:\\Program Files (x86)\\src\\main.rs(7)+0x1a", symbol),
            Some(
                "sandbox!sandbox::debug_panic+0x34 at C:\\Program Files (x86)\\src\\main.rs:7"
                    .to_string()
            )
        );
        assert_eq!(
            nearest(
                "0:000> ln 0x140001234",
                "(00000001`40001200)   sandbox!main+0x34   |  (00000001`40001300)   sandbox!b"
            ),
            Some("sandbox!main+0x34".to_string())
        );
        // A line before the symbol's that names no file and line leaves
        // the symbol without them.
        for previous in [
            "",
            "0:000> ln 0x140001234",
            "    sandbox!main (void)",
            "C:\\src\\main.rs",
            "C:\\src\\main.rs()",
            "C:\\src\\main.rs(12a)",
            "(120)",
            "C:\\src\\main.rs(120)+0x",
            "C:\\src\\main.rs(120)+0xzz",
        ] {
            assert_eq!(
                nearest(previous, "  (00000001`40001200)   sandbox!main"),
                Some("sandbox!main".to_string()),
                "{previous}"
            );
        }
        for line in [
            "0:000> ln 0x140001233",
            "Exact matches:",
            "    sandbox!main (void)",
            "(00000001`40001200)   no symbol here",
            "C:\\src\\main.rs(120)+0x4",
            "",
        ] {
            assert_eq!(nearest("C:\\src\\main.rs(120)", line), None, "{line}");
        }
    }

    #[test]
    fn cdb_s_frames_are_read_between_the_marks() {
        let printed = "\
Microsoft (R) Windows Debugger Version 10.0.26100.1 AMD64
Loading Dump File [C:\\symbols\\sandbox.exe]
0:000> .echo NADIR-SYMBOLICATE-FRAME
NADIR-SYMBOLICATE-FRAME
0:000> ln 0x1400010cf
C:\\src\\main.rs(120)+0x4
(00000001`400010a0)   sandbox!sandbox::debug_panic+0x2f   |  (00000001`40001100)   sandbox!b
Exact matches:
0:000> .echo NADIR-SYMBOLICATE-FRAME
NADIR-SYMBOLICATE-FRAME  
0:000> ln 0x140fff000
0:000> .echo NADIR-SYMBOLICATE-END
NADIR-SYMBOLICATE-END
0:000> q
quit:
";
        assert_eq!(
            read_cdb_frames(printed, 2),
            Ok(vec![
                Some("sandbox!sandbox::debug_panic+0x2f at C:\\src\\main.rs:120".to_string()),
                None,
            ])
        );
        assert_eq!(
            read_cdb_frames(printed, 3),
            Err("it gave 2 frames for the 3 asked".to_string())
        );
        let cut = printed
            .split("0:000> .echo NADIR-SYMBOLICATE-END")
            .next()
            .expect("a part");
        assert_eq!(
            read_cdb_frames(cut, 2),
            Err("it did not reach the end of its script, `NADIR-SYMBOLICATE-END`".to_string())
        );
        assert_eq!(read_cdb_frames("NADIR-SYMBOLICATE-END\n", 0), Ok(vec![]));
    }

    #[test]
    fn what_cdb_says_of_a_dump_is_read_between_the_marks() {
        let printed = "\
Loading Dump File [C:\\crashes\\a.dmp]
User Mini Dump File: Only registers, stack and portions of memory are available
0:000> .echo NADIR-SYMBOLICATE-BEGIN
NADIR-SYMBOLICATE-BEGIN
0:000> .lastevent
Last event: 1a2c.1b30: Stack overflow - code c00000fd (first/second chance not available)
0:000> kn 0x100
 # Child-SP          RetAddr               Call Site
00 000000a1`2b403000 00007ff6`1a2b1080     sandbox!sandbox::overflow+0x12 [C:\\src\\main.rs @ 1000] 
01 000000a1`2b404000 00007ff6`1a2b1080     sandbox!sandbox::overflow+0x40 [C:\\src\\main.rs @ 1001]
02 000000a1`2b405000 00007ffb`00001234     kernel32!BaseThreadInitThunk+0x1d
0:000> .echo NADIR-SYMBOLICATE-END
NADIR-SYMBOLICATE-END
0:000> q
";
        // The script echoes the marks the reader looks for.
        let script: Vec<&str> = DUMP_SCRIPT.lines().collect();
        assert_eq!(
            script.first(),
            Some(&format!(".echo {BEGIN_MARK}").as_str())
        );
        assert_eq!(
            script.get(script.len() - 2),
            Some(&format!(".echo {END_MARK}").as_str())
        );
        let said = read_cdb_section(printed).expect("read");
        assert_eq!(said.first(), Some(&"0:000> .lastevent"));
        assert_eq!(
            said.last(),
            Some(&"02 000000a1`2b405000 00007ffb`00001234     kernel32!BaseThreadInitThunk+0x1d")
        );
        assert_eq!(said.len(), 7);
        assert_eq!(said.iter().filter(|line| has_source_line(line)).count(), 2);
        assert_eq!(
            read_cdb_section("NADIR-SYMBOLICATE-END\n"),
            Err("it did not run its script: no `NADIR-SYMBOLICATE-BEGIN`".to_string())
        );
        assert_eq!(
            read_cdb_section("NADIR-SYMBOLICATE-BEGIN\nhalf\n"),
            Err("it did not reach the end of its script, `NADIR-SYMBOLICATE-END`".to_string())
        );
        for line in [
            "sandbox!main+0x12 [C:\\src\\main.rs @ 7]:",
            "sandbox!main+0x12 [no line]",
            "sandbox!main+0x12",
            "[C:\\src\\main.rs @ 7]",
        ] {
            assert!(!has_source_line(line), "{line}");
        }
    }

    /// A report of this test, its backtrace in full, as the engine writes
    /// one; and this program's load address on Linux, where the first
    /// mapping of offset 0 of its file starts.
    #[inline(never)]
    fn report_of_this_test() -> String {
        let backtrace = format!("{:#}", Backtrace::force_capture());
        let exe = env::current_exe().expect("the test program");
        let name = exe
            .file_name()
            .and_then(|name| name.to_str())
            .expect("a name");
        let loaded = if consts::OS == "windows" {
            // Windows's PowerShell knows where the program was loaded.
            let printed = site::output(Command::new("powershell").args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &format!(
                    "(Get-Process -Id {}).MainModule.BaseAddress.ToInt64()",
                    process::id()
                ),
            ]))
            .expect("ask PowerShell");
            let base: u64 = printed.trim().parse().expect("a number");
            format!("{base:#x}")
        } else if consts::OS == "linux" {
            let maps = fs::read_to_string("/proc/self/maps").expect("read the mappings");
            let line = maps
                .lines()
                .find(|line| {
                    let fields: Vec<&str> = line.split_ascii_whitespace().collect();
                    fields.get(2) == Some(&"00000000")
                        && line.trim_end().ends_with(&*exe.to_string_lossy())
                })
                .expect("the program's first mapping");
            let (start, _) = line.split_once('-').expect("a range");
            format!("0x{start}")
        } else {
            "an unknown address".to_string()
        };
        format!(
            "Nadir crash report\n\n\
             Engine:  nadir_engine 0.5.0, build unknown, debug\n\
             Program: {name}, {}-{}, loaded at {loaded}\n\n\
             Backtrace:\n{}\n\n",
            consts::ARCH,
            consts::OS,
            backtrace.trim_end()
        )
    }

    /// The lines of `out`, the report `text` symbolicated, are the report's
    /// with what was found added; and the frame of the function that
    /// captured the backtrace is followed by `function`, as the tool names
    /// it, and this file. `why` is called only when nothing was found or
    /// the frame lacks its file, and adds what the tool says of the frame
    /// to the failure's message.
    fn assert_found_this_test(
        text: &str,
        found: usize,
        out: &[u8],
        function: &str,
        why: &dyn Fn() -> String,
    ) {
        let out = String::from_utf8(out.to_vec()).expect("UTF-8");
        assert!(found > 0, "{out}\n{}", why());
        // Lines indented by `INDENT` alone were added, where std indents its
        // frames' files further.
        let added = |line: &str| {
            line.strip_prefix(INDENT)
                .is_some_and(|rest| !rest.starts_with(' '))
        };
        let kept: Vec<&str> = out.lines().filter(|line| !added(line)).collect();
        assert_eq!(kept, text.lines().collect::<Vec<_>>());
        let lines: Vec<&str> = out.lines().collect();
        let frame = lines
            .iter()
            .position(|line| frame_address(line).is_some() && line.contains("report_of_this_test"))
            .unwrap_or_else(|| panic!("no frame of the test in:\n{out}"));
        // Right below it, what was found; std's own line of its file comes
        // after, as the test program keeps its debug information.
        let found = lines.get(frame + 1).expect("a line below the frame");
        assert!(
            added(found) && found.contains(function) && found.contains("symbolicate.rs:"),
            "{found}\n{}",
            why()
        );
    }

    /// What cdb says of the frame of [`report_of_this_test`] in `report`,
    /// and of `program`'s symbols, for a failure's message: its symbol
    /// options (`.symopt`, where `SYMOPT_LOAD_LINES` is `0x10`), how it
    /// loaded the program's symbols (`!lmi`, whose load report says
    /// whether it has their lines), and all that `ln` prints of the frame.
    fn what_cdb_says_of_this_test(
        run: &Cdb<'_>,
        program: &Path,
        image: Image,
        text: &str,
        report: &Report,
    ) -> String {
        let lines: Vec<&str> = text.lines().collect();
        let Some(address) = report
            .offsets()
            .into_iter()
            .find(|&(line, _)| {
                lines
                    .get(line)
                    .is_some_and(|line| line.contains("report_of_this_test"))
            })
            .and_then(|(_, offset)| image.base.checked_add(offset))
        else {
            return "the report has no frame of the test to ask cdb about".to_string();
        };
        let script = format!(".symopt\n!lmi {:#x}\nln {address:#x}\nq\n", image.base);
        match run.run(program, &script) {
            Ok(printed) => format!("what cdb says of the frame:\n{printed}"),
            Err(why) => format!("cdb could not be asked about the frame: {why}"),
        }
    }

    /// The test program is read as a crash report's program: on Linux with
    /// `addr2line`, on Windows with cdb, from its PDB beside it. This test's
    /// frame comes out with its function and this file. On macOS, the report
    /// is refused until its task.
    #[test]
    fn a_report_s_frames_are_found_in_its_program() {
        let text = report_of_this_test();
        let report = Report::parse(&text);
        match consts::OS {
            "windows" => {
                let report = report.expect("a report");
                let exe = env::current_exe().expect("the test program");
                let folder = exe.parent().expect("the program's folder");
                let header = read_header(&exe, PE_HEADER_BYTES).expect("read the test program");
                let image = Image::read(&header).expect("a 64-bit program");
                let cdb = cdb().unwrap_or_else(|why| panic!("{why}"));
                let work = scratch("cdb");
                let run = Cdb {
                    cdb: &cdb,
                    symbols: folder,
                    work: &work,
                };
                let mut out = Vec::new();
                let found = run
                    .frames(&text, &report, &exe, image, &mut out)
                    .expect("symbolicated");
                // cdb names the module, and the offset in the function.
                assert_found_this_test(
                    &text,
                    found,
                    &out,
                    "symbolicate::tests::report_of_this_test+0x",
                    &|| what_cdb_says_of_this_test(&run, &exe, image, &text, &report),
                );
                fs::remove_dir_all(&work).expect("remove the test folder");
            }
            "macos" => assert!(
                report
                    .as_ref()
                    .is_err_and(|why| why.contains("roadmap task M1.6")),
                "{report:?}"
            ),
            _ => {
                let report = report.expect("a report");
                let exe = env::current_exe().expect("the test program");
                let header = read_header(&exe, 64).expect("read the test program");
                assert_eq!(position_independent(&header), Ok(()));
                let mut out = Vec::new();
                let found = symbolicate(&text, &report, &exe, &mut out).expect("symbolicated");
                assert_found_this_test(
                    &text,
                    found,
                    &out,
                    "symbolicate::tests::report_of_this_test at ",
                    &String::new,
                );
            }
        }
    }
}
