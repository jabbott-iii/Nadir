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
//! with the function, file and line of each frame of its program, from the
//! symbols that `cargo xtask dist` keeps (`docs/05-release.md`,
//! "Symbolication"; ADR-0096).
//!
//! 1. Reads the report: the engine's version (`Engine:`), the program's file
//!    name, target and load address (`Program:`), and the backtrace's
//!    frames, each with its address.
//! 2. Finds the release's symbols, `nadir-<version>-<target>-symbols.tar.gz`,
//!    in `DIR` or `target/dist`, and unpacks it with `tar` into
//!    `target/symbolicate`.
//! 3. Checks that the program there is position-independent (ELF type
//!    `ET_DYN`): only then is an address less the load address the
//!    address in the file.
//! 4. Runs binutils' `addr2line` once over all the frames' offsets: each
//!    frame's address, less the load address, less one. A frame's address
//!    is where its call returns to, the instruction after the call, so one
//!    byte back is the call itself, as std looks it up too.
//! 5. Prints the report, each frame that `addr2line` found followed by its
//!    function, file and line, and the calls inlined into it. A frame of
//!    another library is found nowhere, and stays as it is.
//!
//! It reads reports from Linux only, so far: Windows's come with roadmap
//! M11.3, and macOS's with M1.6.

use std::env::consts;
use std::fs::{self, File};
use std::io::{Read, Write};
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

/// The most read of a report: they are some kilobytes.
const MAX_REPORT_BYTES: u64 = 16 * 1024 * 1024;

/// How far the lines that `addr2line` gives are indented below their
/// frame's: past the frame's number, as std indents a frame's file.
const INDENT: &str = "             ";

/// What the engine writes for a program whose file name it could not read.
const UNKNOWN_PROGRAM: &str = "an unknown program";

/// What `addr2line -p` prints for an address it found nothing at.
const NOT_FOUND: &str = "?? ??:0";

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
    let text = read_report(&path)?;
    let report = Report::parse(&text).map_err(refused)?;
    let archive = symbols.join(format!("{}.tar.gz", report.symbols_stem()));
    if !archive.is_file() {
        return Err(refused(format!(
            "there are no symbols for nadir {} on {}: `{}` is not there. Download it from \
             the release, or build it with `cargo xtask dist`",
            report.version,
            report.triple,
            archive.display()
        )));
    }
    let program = unpack(&archive, &report, &root.join(WORK)).map_err(refused)?;
    let header = read_header(&program)?;
    position_independent(&header).map_err(|why| {
        refused(format!(
            "its program in the symbols, `{}`, {why}",
            program.display()
        ))
    })?;
    let found = symbolicate(&text, &report, &program, out)?;
    let archive_name = archive
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let total = report.frames.len();
    let summary = if found == 0 {
        format!(
            "symbolicate: no frame of {total} was found in {archive_name}: are these the symbols \
             of the build that wrote the report?"
        )
    } else {
        format!(
            "symbolicate: {found} of {total} frames found in the symbols of {}, in {archive_name}",
            report.program
        )
    };
    writeln!(out, "{summary}").map_err(Error::Output)?;
    Ok(found > 0)
}

/// The text of the report at `path`, its first [`MAX_REPORT_BYTES`], with
/// what is not UTF-8 replaced.
fn read_report(path: &Path) -> Result<String, Error> {
    let read = |source| Error::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(read)?
        .take(MAX_REPORT_BYTES)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// What a crash report says that `symbolicate` needs.
#[derive(Debug, PartialEq, Eq)]
struct Report {
    /// The engine's version, as `nadir_engine` gave it.
    version: String,
    /// The release target the program was built for.
    triple: String,
    /// The program's file name.
    program: String,
    /// Where the program's file started in memory.
    load_address: u64,
    /// The backtrace's frames, in order: each one's line in the report,
    /// counted from 0, and its address.
    frames: Vec<(usize, u64)>,
}

impl Report {
    /// Reads `text`, or says why it cannot be symbolicated.
    fn parse(text: &str) -> Result<Self, String> {
        let lines: Vec<&str> = text.lines().collect();
        let field = |name: &str| {
            lines
                .iter()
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
        let triple = triple(target)?;
        if name == UNKNOWN_PROGRAM || !is_file_name(name) {
            return Err(format!(
                "its `Program:` line does not name a program's file: `{name}`"
            ));
        }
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
            version: version.to_string(),
            triple,
            program: name.to_string(),
            load_address,
            frames,
        })
    }

    /// The name of the symbols' archive, without its extension, as `cargo
    /// xtask dist` names it.
    fn symbols_stem(&self) -> String {
        format!("nadir-{}-{}-symbols", self.version, self.triple)
    }

    /// The offset in the program of each frame's call, with the frame's
    /// line in the report: its address less the load address, less one. A
    /// frame below the program's start has none.
    fn offsets(&self) -> Vec<(usize, u64)> {
        self.frames
            .iter()
            .filter_map(|&(line, address)| {
                let offset = address.checked_sub(self.load_address)?.checked_sub(1)?;
                Some((line, offset))
            })
            .collect()
    }
}

/// The release target of `target`, a report's `<arch>-<os>`, or why it
/// cannot be read yet.
fn triple(target: &str) -> Result<String, String> {
    match target.split_once('-') {
        Some((arch @ ("x86_64" | "aarch64"), "linux")) => Ok(format!("{arch}-unknown-linux-gnu")),
        Some((_, "windows")) => Err(format!(
            "it is from Windows ({target}): reports from Windows are read from roadmap task \
             M11.3 on"
        )),
        Some((_, "macos")) => Err(format!(
            "it is from macOS ({target}): reports from macOS are read from roadmap task M1.6 on"
        )),
        _ => Err(format!("no release is built for its target, `{target}`")),
    }
}

/// Whether `name` is a file's name alone, with no folder.
fn is_file_name(name: &str) -> bool {
    Path::new(name).file_name().and_then(|file| file.to_str()) == Some(name)
}

/// The address of a frame of a full backtrace, as `   7:     0x5e48d24930cf
/// - name` gives it, or `None` if `line` is not such a frame.
fn frame_address(line: &str) -> Option<u64> {
    let (number, rest) = line.trim_start().split_once(':')?;
    number.parse::<u32>().ok()?;
    let (address, _name) = rest.trim_start().split_once(" - ")?;
    u64::from_str_radix(address.strip_prefix("0x")?, 16).ok()
}

/// Unpacks `archive` into `work`, and returns the path of `report`'s
/// program in it, or says why it is not there.
fn unpack(archive: &Path, report: &Report, work: &Path) -> Result<PathBuf, String> {
    let folder = work.join(report.symbols_stem());
    match fs::remove_dir_all(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(format!("`{}` cannot be emptied: {error}", folder.display())),
    }
    site::make_dir(work).map_err(|error| error.to_string())?;
    site::run(tar().arg("-xzf").arg(archive).arg("-C").arg(work))
        .map_err(|error| error.to_string())?;
    let program = folder.join(&report.program);
    if program.is_file() {
        Ok(program)
    } else {
        Err(format!(
            "its program, `{}`, is not in `{}`",
            report.program,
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

/// The first bytes of the file at `path`: enough for an ELF header's type.
fn read_header(path: &Path) -> Result<Vec<u8>, Error> {
    let read = |source| Error::Read {
        path: path.to_path_buf(),
        source,
    };
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(read)?
        .take(64)
        .read_to_end(&mut bytes)
        .map_err(read)?;
    Ok(bytes)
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
    let mut found_at = vec![None; text.lines().count()];
    let mut found = 0;
    for ((_, lines), (line, _)) in entries.into_iter().zip(&offsets) {
        if let (Some(lines), Some(slot)) = (lines, found_at.get_mut(*line)) {
            *slot = Some(lines);
            found += 1;
        }
    }
    for (line, found) in text.lines().zip(found_at) {
        writeln!(out, "{line}").map_err(Error::Output)?;
        for found in found.iter().flatten() {
            writeln!(out, "{INDENT}{found}").map_err(Error::Output)?;
        }
    }
    Ok(found)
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
                version: "0.5.0".to_string(),
                triple: "x86_64-unknown-linux-gnu".to_string(),
                program: "sandbox".to_string(),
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
            report.symbols_stem(),
            "nadir-0.5.0-x86_64-unknown-linux-gnu-symbols"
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
        assert_eq!(report.triple, "aarch64-unknown-linux-gnu");
        assert_eq!(report.program, "game");
        assert_eq!(report.load_address, 0xaaaa_d000_0000);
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
                program("sandbox.exe, x86_64-windows, loaded at an unknown address"),
                "it is from Windows (x86_64-windows): reports from Windows are read from \
                 roadmap task M11.3 on"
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
        let stem = report.symbols_stem();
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

        let program = unpack(&archive, &report, &work).expect("the program");
        assert_eq!(program, work.join(&stem).join("sandbox"));
        assert_eq!(fs::read_to_string(&program).expect("read"), "the program");
        assert!(!work.join(&stem).join("old").exists());

        let game =
            Report::parse(&with_program("game, x86_64-linux, loaded at 0x1000")).expect("a report");
        assert_eq!(
            unpack(&archive, &game, &work),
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
        fs::remove_dir_all(&root).expect("remove the test folder");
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
        let loaded = if consts::OS == "linux" {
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

    /// The test program is read as a crash report's program, with
    /// `addr2line`: this test's frame comes out with its function and this
    /// file. Away from Linux, the report is refused until its task.
    #[test]
    fn a_report_s_frames_are_found_in_its_program() {
        let text = report_of_this_test();
        let report = Report::parse(&text);
        match consts::OS {
            "windows" => assert!(
                report
                    .as_ref()
                    .is_err_and(|why| why.contains("roadmap task M11.3")),
                "{report:?}"
            ),
            "macos" => assert!(
                report
                    .as_ref()
                    .is_err_and(|why| why.contains("roadmap task M1.6")),
                "{report:?}"
            ),
            _ => {
                let report = report.expect("a report");
                let exe = env::current_exe().expect("the test program");
                let header = read_header(&exe).expect("read the test program");
                assert_eq!(position_independent(&header), Ok(()));
                let mut out = Vec::new();
                let found = symbolicate(&text, &report, &exe, &mut out).expect("symbolicated");
                let out = String::from_utf8(out).expect("UTF-8");
                assert!(found > 0, "{out}");
                // The report, line for line, with what was found added: lines
                // indented by `INDENT` alone, where std's own indent its
                // frames' files further.
                let added = |line: &str| {
                    line.strip_prefix(INDENT)
                        .is_some_and(|rest| !rest.starts_with(' '))
                };
                let kept: Vec<&str> = out.lines().filter(|line| !added(line)).collect();
                assert_eq!(kept, text.lines().collect::<Vec<_>>());
                // The frame of the function that captured the backtrace,
                // then its function and file below it.
                let lines: Vec<&str> = out.lines().collect();
                let frame = lines
                    .iter()
                    .position(|line| {
                        frame_address(line).is_some() && line.contains("report_of_this_test")
                    })
                    .unwrap_or_else(|| panic!("no frame of the test in:\n{out}"));
                // Right below it, what was found; std's own line of its file
                // comes after, as the test program keeps its debug
                // information.
                let found = lines.get(frame + 1).expect("a line below the frame");
                assert!(
                    added(found)
                        && found.contains("symbolicate::tests::report_of_this_test at ")
                        && found.contains("symbolicate.rs:"),
                    "{found}"
                );
            }
        }
    }
}
