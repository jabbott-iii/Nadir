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

//! Command-line interface for the Nadir offline asset pipeline.
//!
//! `nadir-cook [--force] [--check | --watch] [--report] SOURCE OUT` cooks
//! the files below `SOURCE` into `OUT`, says which jobs a cook would cook
//! (`--check`), or cooks again whenever a file changes (`--watch`), in
//! lines for people or, with `--report`, in the cook's report, which the
//! studio reads (ADR-0109). `cargo xtask cook` runs it on `assets/` and
//! `target/cooked/`.

mod records;
mod watch;

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use nadir_codec::cook_report::{Record, Run};
use nadir_codec::{Limits, kpak};
use nadir_cook::{Counts, JobState, Options, PACK, Report, SoundEncoding};
use nadir_core::cli::Args;
use nadir_core::hash::fnv1a64;

use crate::records::Failure;
use crate::watch::Stop;

/// The exit code for a cook that failed.
const EXIT_FAILED: u8 = 1;
/// The exit code for a command line that was not understood.
const EXIT_USAGE: u8 = 2;

/// What `--version` prints, and the start of [`cooker`].
const VERSION: &str = concat!("nadir-cook ", env!("CARGO_PKG_VERSION"));

const USAGE: &str = "Usage: nadir-cook [--force] [--check | --watch] [--report] SOURCE OUT

Cooks the files below SOURCE into OUT: each folder's PNG images, Aseprite
exports and BMFont fonts into an atlas, `atlas/<group>_<n>.qoi` and
`atlas/<group>.kbj`, with each font's `atlas/<font>.font.kbj`; each WAV
below `audio/` into `audio/<name>.kpcm` or `audio/<name>.qoa`; each JSONC
file below `data/` into KBJ, `data/<name>.kbj`; each LDtk project's levels
into `levels/<name>.klvl`; and every file it writes into one pack,
`game.kpak`. A job whose files did not change since the last cook into OUT
is left as it is.

Options:
  --force    Cook every job, whatever the cache in OUT says
  --check    Say which jobs a cook would cook, and write nothing
  --watch    Cook again whenever a file below SOURCE changes, until stopped
  --report   Write the cook's report, a JSON object a line, in place of
             lines for people
  --help     Show this
  --version  Show the version
";

/// Whether a run cooks or checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Cooks, as `nadir_cook::cook` does.
    Cook,
    /// Writes nothing, and says which jobs a cook would cook, as
    /// `nadir_cook::check` does.
    Check,
}

impl Mode {
    /// The run as the report names it.
    fn run(self) -> Run {
        match self {
            Self::Cook => Run::Cook,
            Self::Check => Run::Check,
        }
    }
}

/// How to say what a run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    /// Lines for people: each job on standard output, and the warnings,
    /// the files not cooked and the errors on standard error.
    Text,
    /// The cook's report on standard output, and nothing on standard
    /// error (`--report`).
    Report,
}

/// The source folder and the output folder, as given.
struct Folders<'a> {
    source: &'a str,
    out: &'a str,
}

fn main() -> ExitCode {
    // A folder's name is used as given, never with bad bytes replaced.
    if std::env::args_os()
        .skip(1)
        .any(|arg| arg.to_str().is_none())
    {
        return usage("an argument is not valid Unicode");
    }
    let mut args = Args::from_env();
    if args.flag("--help") {
        return say(&mut io::stdout(), USAGE, ExitCode::SUCCESS);
    }
    if args.flag("--version") {
        return say(
            &mut io::stdout(),
            &format!("{VERSION}\n"),
            ExitCode::SUCCESS,
        );
    }
    let force = args.flag("--force");
    let check = args.flag("--check");
    let watching = args.flag("--watch");
    let report = args.flag("--report");
    let paths = match args.finish() {
        Ok(paths) => paths,
        Err(error) => return usage(&error.to_string()),
    };
    let [source, out] = paths.as_slice() else {
        return usage("give the source folder and the output folder");
    };
    if check && watching {
        return usage("`--check` and `--watch` do not go together");
    }
    let folders = Folders { source, out };
    let options = Options {
        force,
        cooker: cooker(),
    };
    let format = if report { Format::Report } else { Format::Text };
    let (mut stdout, mut stderr) = (io::stdout(), io::stderr());
    if format == Format::Report && write_records(&mut stdout, &[records::header(VERSION)]).is_err()
    {
        return ExitCode::from(EXIT_FAILED);
    }
    if watching {
        return watch(&folders, &options, format, &mut stdout, &mut stderr);
    }
    let mode = if check { Mode::Check } else { Mode::Cook };
    match once(&folders, mode, &options, format, &mut stdout, &mut stderr) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) | Err(_) => ExitCode::from(EXIT_FAILED),
    }
}

/// Cooks or checks, as `mode` says, and says what it did as `format`
/// says: in a report, a cook that fails is followed by a check, whose jobs
/// its records give ([`records`]). Gives whether the run succeeded; a
/// check succeeds whatever it finds stale.
///
/// # Errors
///
/// Standard output cannot be written. Standard error is written as it can
/// be: if it is closed, there is nobody left to warn.
fn once(
    folders: &Folders<'_>,
    mode: Mode,
    options: &Options,
    format: Format,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> io::Result<bool> {
    let (source, out) = (Path::new(folders.source), Path::new(folders.out));
    let result = match mode {
        Mode::Cook => nadir_cook::cook(source, out, options),
        Mode::Check => nadir_cook::check(source, out, options),
    };
    let ok = result.is_ok();
    match format {
        Format::Text => match result {
            Ok(report) => {
                let (text, warnings) = match mode {
                    Mode::Cook => {
                        let (mut text, warnings) = describe(&report, folders.out);
                        text.push_str(&describe_pack(out));
                        (text, warnings)
                    }
                    Mode::Check => describe_check(&report, folders.out),
                };
                let _ = stderr.write_all(warnings.as_bytes());
                stdout.write_all(text.as_bytes())?;
                stdout.flush()?;
            }
            Err(error) => {
                let _ = writeln!(stderr, "nadir-cook: {error}");
            }
        },
        Format::Report => {
            let records = match result {
                Ok(report) => records::run(mode.run(), Some(&report), None),
                Err(error) => {
                    // The cook resolves the source folder as this does, so
                    // the paths of its errors start with this one.
                    let resolved = fs::canonicalize(source).ok();
                    let failure = Failure::new(&error, resolved.as_deref());
                    let checked = match mode {
                        Mode::Cook => nadir_cook::check(source, out, options).ok(),
                        Mode::Check => None,
                    };
                    records::run(mode.run(), checked.as_ref(), Some(failure))
                }
            };
            write_records(stdout, &records)?;
        }
    }
    Ok(ok)
}

/// Writes `records` to `to` as lines of the report, at once.
fn write_records(to: &mut dyn Write, records: &[Record]) -> io::Result<()> {
    for record in records {
        to.write_all(records::line(record).as_bytes())?;
    }
    to.flush()
}

/// Cooks, then cooks again whenever a file below the source folder
/// changes ([`watch`]), only the first cook forced, until stopped. In
/// lines for people, says how long each cook took, and how long since the
/// change it cooks was seen.
fn watch(
    folders: &Folders<'_>,
    options: &Options,
    format: Format,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    let mut first = true;
    let stop = watch::run(Path::new(folders.source), |seen| {
        let options = Options {
            force: options.force && first,
            ..options.clone()
        };
        first = false;
        let started = Instant::now();
        let ok = once(folders, Mode::Cook, &options, format, stdout, stderr)?;
        if format == Format::Text {
            let took = started.elapsed().as_secs_f64();
            let mut text = match (ok, seen) {
                (true, None) => format!("cook: cooked in {took:.2} s\n"),
                (true, Some(seen)) => format!(
                    "cook: cooked in {took:.2} s, {:.2} s after the change was seen\n",
                    seen.elapsed().as_secs_f64()
                ),
                (false, _) => format!("cook: failed in {took:.2} s; watching still\n"),
            };
            if seen.is_none() {
                text.push_str(&format!(
                    "cook: watching {} every {} ms; Ctrl+C stops\n",
                    folders.source,
                    watch::INTERVAL.as_millis()
                ));
            }
            stdout.write_all(text.as_bytes())?;
            stdout.flush()?;
        }
        Ok(())
    });
    match stop {
        Ok(never) => match never {},
        Err(Stop::Look(error)) => {
            match format {
                Format::Text => {
                    let _ = writeln!(stderr, "nadir-cook: {error}");
                }
                Format::Report => {
                    let failure = Failure::new(&error, None);
                    let _ = write_records(stdout, &records::run(Run::Cook, None, Some(failure)));
                }
            }
            ExitCode::from(EXIT_FAILED)
        }
        Err(Stop::Write(error)) => {
            // Whoever read standard output went away, such as a studio
            // that closed: the watch ends with it.
            let _ = writeln!(stderr, "nadir-cook: could not write the output: {error}");
            ExitCode::from(EXIT_FAILED)
        }
    }
}

/// Writes `text` to `to`, and returns `code`, or a failure if it could not
/// be written.
fn say(to: &mut dyn Write, text: &str, code: ExitCode) -> ExitCode {
    match to.write_all(text.as_bytes()) {
        Ok(()) => code,
        Err(_) => ExitCode::from(EXIT_FAILED),
    }
}

fn usage(error: &str) -> ExitCode {
    say(
        &mut io::stderr(),
        &format!("nadir-cook: {error}\n\n{USAGE}"),
        ExitCode::from(EXIT_USAGE),
    )
}

/// The cooker: this version and a hash of this executable, so that a cook
/// built anew cooks everything again.
fn cooker() -> String {
    let version = VERSION;
    let hash = std::env::current_exe()
        .and_then(std::fs::read)
        .map(|bytes| format!("{:016x}", fnv1a64(&bytes)));
    match hash {
        Ok(hash) => format!("{version} {hash}"),
        // Every cook then cooks everything, which is slow but right.
        Err(_) => format!("{version} unknown {}", std::process::id()),
    }
}

/// What to print: the jobs, then the warnings and the skipped files.
fn describe(report: &Report, out: &str) -> (String, String) {
    let mut text = String::new();
    let mut cooked = 0;
    for job in &report.jobs {
        let line = match job.counts {
            Some(Counts::Atlas {
                sprites,
                pages,
                clips,
                fonts,
            }) => {
                let mut made = format!("{} on {}", count(sprites, "sprite"), count(pages, "page"));
                for (n, thing) in [(clips, "clip"), (fonts, "font")] {
                    if n > 0 {
                        made.push_str(&format!(", {}", count(n, thing)));
                    }
                }
                format!("cook: {}: {made}\n", job.name)
            }
            Some(Counts::Levels { levels, entities }) => {
                let entities = match entities {
                    1 => "1 entity".to_string(),
                    n => format!("{n} entities"),
                };
                format!(
                    "cook: {}: {}, {entities}\n",
                    job.name,
                    count(levels, "level")
                )
            }
            Some(Counts::Sound {
                encoding,
                frames,
                sample_rate,
            }) => {
                let encoding = match encoding {
                    SoundEncoding::Qoa => "QOA",
                    _ => "PCM16",
                };
                let seconds = frames as f64 / f64::from(sample_rate.max(1));
                format!(
                    "cook: {}: {encoding}, {seconds:.2} s at {sample_rate} Hz\n",
                    job.name
                )
            }
            Some(_) => format!("cook: {}: cooked\n", job.name),
            None => format!("cook: {}: up to date\n", job.name),
        };
        if job.counts.is_some() {
            cooked += 1;
        }
        text.push_str(&line);
    }
    text.push_str(&format!(
        "cook: {} cooked, {} up to date, into {out}\n",
        count(cooked, "job"),
        report.jobs.len() - cooked
    ));
    (text, warnings(report))
}

/// What a check prints: each job, stale or up to date, then the warnings
/// and the skipped files.
fn describe_check(report: &Report, out: &str) -> (String, String) {
    let mut text = String::new();
    let mut stale = 0;
    for job in &report.jobs {
        let state = match job.state {
            JobState::Stale => {
                stale += 1;
                "stale"
            }
            JobState::Fresh => "up to date",
            // A check cooks nothing.
            JobState::Cooked => "cooked",
        };
        text.push_str(&format!("cook: {}: {state}\n", job.name));
    }
    text.push_str(&format!(
        "cook: {} stale, {} up to date, in {out}\n",
        count(stale, "job"),
        report.jobs.len() - stale
    ));
    (text, warnings(report))
}

/// The warnings, then the files not cooked, with why.
fn warnings(report: &Report) -> String {
    let mut warnings = String::new();
    for warning in &report.warnings {
        warnings.push_str(&format!("warning: {warning}\n"));
    }
    if !report.skipped.is_empty() {
        warnings.push_str(&format!(
            "warning: {} not cooked:\n",
            count(report.skipped.len(), "file")
        ));
        for (path, why) in &report.skipped {
            warnings.push_str(&format!("  {path}: {why}\n"));
        }
    }
    warnings
}

/// The pack's line: how many files it holds, in how many bytes, from its
/// header.
fn describe_pack(out: &Path) -> String {
    let header = File::open(out.join(PACK)).and_then(|mut file| {
        let size = file.metadata()?.len();
        let mut start = [0; kpak::HEADER_SIZE];
        file.read_exact(&mut start)?;
        Ok((kpak::header(&start, size, Limits::default()), size))
    });
    match header {
        Ok((Ok(header), size)) => format!(
            "cook: {PACK}: {} in {size} bytes\n",
            count(header.entry_count as usize, "file")
        ),
        // The cook read the pack back before it wrote it, so only
        // something else can have changed it since.
        _ => format!("cook: {PACK}: cannot be read\n"),
    }
}

/// `n things`, or `1 thing`.
fn count(n: usize, thing: &str) -> String {
    if n == 1 {
        format!("1 {thing}")
    } else {
        format!("{n} {thing}s")
    }
}

#[cfg(test)]
mod tests {
    use nadir_codec::cook_report::Kind;
    use nadir_cook::JobReport;

    use super::*;

    #[test]
    fn a_report_names_each_job_then_what_was_not_cooked() {
        let report = Report {
            jobs: vec![
                JobReport {
                    name: "atlas/fonts".to_string(),
                    kind: Kind::Atlas,
                    state: JobState::Cooked,
                    files: 3,
                    counts: Some(Counts::Atlas {
                        sprites: 1,
                        pages: 1,
                        clips: 0,
                        fonts: 1,
                    }),
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "atlas/sprites".to_string(),
                    kind: Kind::Atlas,
                    state: JobState::Cooked,
                    files: 3,
                    counts: Some(Counts::Atlas {
                        sprites: 5,
                        pages: 1,
                        clips: 2,
                        fonts: 0,
                    }),
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "atlas/ui".to_string(),
                    kind: Kind::Atlas,
                    state: JobState::Fresh,
                    files: 2,
                    counts: None,
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "audio/music/theme".to_string(),
                    kind: Kind::Sound,
                    state: JobState::Cooked,
                    files: 1,
                    counts: Some(Counts::Sound {
                        encoding: SoundEncoding::Qoa,
                        frames: 96_000,
                        sample_rate: 48_000,
                    }),
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "audio/sfx/step".to_string(),
                    kind: Kind::Sound,
                    state: JobState::Cooked,
                    files: 1,
                    counts: Some(Counts::Sound {
                        encoding: SoundEncoding::Pcm16,
                        frames: 11_025,
                        sample_rate: 22_050,
                    }),
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "data/items".to_string(),
                    kind: Kind::Data,
                    state: JobState::Cooked,
                    files: 1,
                    counts: Some(Counts::Data),
                    inputs: Vec::new(),
                },
                JobReport {
                    name: "ldtk/levels/world".to_string(),
                    kind: Kind::Levels,
                    state: JobState::Cooked,
                    files: 2,
                    counts: Some(Counts::Levels {
                        levels: 2,
                        entities: 1,
                    }),
                    inputs: Vec::new(),
                },
            ],
            skipped: vec![(
                "sprites/atlas.qoi".to_string(),
                "no pipeline cooks it yet".to_string(),
            )],
            warnings: vec!["`sprites/rock.png` has gAMA chunks".to_string()],
        };
        let (text, warnings) = describe(&report, "target/cooked");
        assert_eq!(
            text,
            "cook: atlas/fonts: 1 sprite on 1 page, 1 font\n\
             cook: atlas/sprites: 5 sprites on 1 page, 2 clips\n\
             cook: atlas/ui: up to date\n\
             cook: audio/music/theme: QOA, 2.00 s at 48000 Hz\n\
             cook: audio/sfx/step: PCM16, 0.50 s at 22050 Hz\n\
             cook: data/items: cooked\n\
             cook: ldtk/levels/world: 2 levels, 1 entity\n\
             cook: 6 jobs cooked, 1 up to date, into target/cooked\n"
        );
        assert_eq!(
            warnings,
            "warning: `sprites/rock.png` has gAMA chunks\n\
             warning: 1 file not cooked:\n  sprites/atlas.qoi: no pipeline cooks it yet\n"
        );
    }

    #[test]
    fn a_check_names_each_job_stale_or_up_to_date() {
        let job = |name: &str, kind, state| JobReport {
            name: name.to_string(),
            kind,
            state,
            files: 0,
            counts: None,
            inputs: Vec::new(),
        };
        let report = Report {
            jobs: vec![
                job("atlas/sprites", Kind::Atlas, JobState::Stale),
                job("audio/sfx/step", Kind::Sound, JobState::Fresh),
                job("data/items", Kind::Data, JobState::Stale),
            ],
            skipped: vec![("readme.md".to_string(), "no pipeline cooks it".to_string())],
            warnings: Vec::new(),
        };
        let (text, warnings) = describe_check(&report, "target/cooked");
        assert_eq!(
            text,
            "cook: atlas/sprites: stale\n\
             cook: audio/sfx/step: up to date\n\
             cook: data/items: stale\n\
             cook: 2 jobs stale, 1 up to date, in target/cooked\n"
        );
        assert_eq!(
            warnings,
            "warning: 1 file not cooked:\n  readme.md: no pipeline cooks it\n"
        );
        let one = Report {
            jobs: vec![job("data/items", Kind::Data, JobState::Stale)],
            ..Report::default()
        };
        assert_eq!(
            describe_check(&one, "out"),
            (
                "cook: data/items: stale\ncook: 1 job stale, 0 up to date, in out\n".to_string(),
                String::new()
            )
        );
    }

    #[test]
    fn the_pack_s_line_says_what_it_holds() {
        let root =
            std::env::temp_dir().join(format!("nadir-cook-pack-line-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (source, out) = (root.join("assets"), root.join("cooked"));
        std::fs::create_dir_all(source.join("data")).unwrap();
        std::fs::write(source.join("data/items.jsonc"), "[1, 2, 3]").unwrap();
        assert_eq!(describe_pack(&out), "cook: game.kpak: cannot be read\n");
        let options = Options {
            force: false,
            cooker: "test".to_string(),
        };
        nadir_cook::cook(&source, &out, &options).unwrap();
        let size = std::fs::metadata(out.join(PACK)).unwrap().len();
        assert_eq!(
            describe_pack(&out),
            format!("cook: game.kpak: 1 file in {size} bytes\n")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_cooker_is_this_build() {
        let cooker = cooker();
        assert!(cooker.starts_with("nadir-cook "), "{cooker}");
        assert_eq!(cooker, super::cooker(), "the same build each time");
    }
}
