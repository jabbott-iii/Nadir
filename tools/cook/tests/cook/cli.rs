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

//! The `nadir-cook` command itself: its lines for people, its report
//! (`--report`), its check (`--check`) and its watch (`--watch`), run as a
//! process, as `cargo xtask cook` and the studio run it.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use nadir_codec::Limits;
use nadir_codec::cook_report::{self, Record, Role, Run, State};

use crate::common::{age, dir, plain, write};

/// The command, as Cargo built it for these tests.
const COOK: &str = env!("CARGO_BIN_EXE_nadir-cook");

/// The report's first line.
fn header() -> Record {
    Record::Report {
        version: cook_report::VERSION,
        cook: concat!("nadir-cook ", env!("CARGO_PKG_VERSION")).to_string(),
    }
}

/// [`crate::tree`] and a data file, in `root/assets`, with `root/cooked`
/// for the output.
fn sources(root: &Path) -> (PathBuf, PathBuf) {
    let (source, out) = (root.join("assets"), root.join("cooked"));
    crate::tree(&source);
    write(&source, "data/items.jsonc", "[1, 2, 3]");
    (source, out)
}

/// Puts `bytes` at `path` below `source` in one step, as many editors
/// save: written beside the source folder, then renamed into place. A
/// watch that looked while a file was half written, and again before the
/// rest came, would cook it half written, and cook again once it is whole
/// (ADR-0042); a test of what a change cooks hands it whole files.
fn replace(source: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let incoming = source.with_file_name("incoming");
    std::fs::write(&incoming, bytes).expect("write the new file");
    std::fs::rename(&incoming, source.join(path)).expect("put it in place");
}

/// Runs the command with `args`, then `source` and `out`.
fn cook(args: &[&str], source: &Path, out: &Path) -> Output {
    Command::new(COOK)
        .args(args)
        .arg(source)
        .arg(out)
        .output()
        .expect("the command runs")
}

/// Each line of `stdout`, read as a record.
fn records(stdout: &[u8]) -> Vec<Record> {
    std::str::from_utf8(stdout)
        .expect("UTF-8")
        .lines()
        .map(|line| cook_report::read(line, Limits::default()).expect("a record"))
        .collect()
}

/// A job's record, by its name and state, with what the library's check
/// says it reads.
fn job(source: &Path, name: &str, state: State) -> Record {
    // Into a folder that is not there, which the check does not make.
    let nowhere = source.with_file_name("nowhere");
    let checked = nadir_cook::check(source, &nowhere, &Default::default()).expect("a check");
    let job = checked
        .jobs
        .into_iter()
        .find(|job| job.name == name)
        .expect("the job");
    Record::Job(cook_report::Job {
        name: job.name,
        kind: job.kind,
        state,
        inputs: job.inputs,
    })
}

/// The jobs of [`sources`], each in the state given.
fn jobs(source: &Path, states: [State; 4]) -> Vec<Record> {
    ["atlas/chars", "atlas/tiles", "atlas/world", "data/items"]
        .into_iter()
        .zip(states)
        .map(|(name, state)| job(source, name, state))
        .collect()
}

/// The record of the file nothing cooks.
fn readme() -> Record {
    Record::Skipped {
        path: "readme.md".to_string(),
        reason: "no pipeline cooks it yet".to_string(),
    }
}

/// A run's records: its start, `middle`, and its end.
fn run(run: Run, middle: Vec<Record>, ok: bool) -> Vec<Record> {
    let mut records = vec![Record::Start { run }];
    records.extend(middle);
    records.push(Record::End { ok });
    records
}

#[test]
fn a_report_gives_the_run_s_jobs_and_files_not_cooked_on_standard_output() {
    let root = dir("cli-report");
    let (source, out) = sources(&root);
    let first = cook(&["--report"], &source, &out);
    assert_eq!(first.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&first.stderr), "");
    let cooked = [State::Cooked; 4];
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Cook,
        [jobs(&source, cooked), vec![readme()]].concat(),
        true,
    ));
    assert_eq!(records(&first.stdout), expected);

    let again = cook(&["--report"], &source, &out);
    assert_eq!(again.status.code(), Some(0));
    let mut expected = vec![header()];
    let fresh = [State::Fresh; 4];
    expected.extend(run(
        Run::Cook,
        [jobs(&source, fresh), vec![readme()]].concat(),
        true,
    ));
    assert_eq!(records(&again.stdout), expected);
}

#[test]
fn a_check_says_which_jobs_are_stale_and_writes_nothing() {
    let root = dir("cli-check");
    let (source, out) = sources(&root);
    let text = cook(&["--check"], &source, &out);
    assert_eq!(text.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&text.stdout),
        format!(
            "cook: atlas/chars: stale\n\
             cook: atlas/tiles: stale\n\
             cook: atlas/world: stale\n\
             cook: data/items: stale\n\
             cook: 4 jobs stale, 0 up to date, in {}\n",
            out.display()
        )
    );
    assert_eq!(
        String::from_utf8_lossy(&text.stderr),
        "warning: 1 file not cooked:\n  readme.md: no pipeline cooks it yet\n"
    );
    assert!(!out.exists(), "the check made the output folder");

    let report = cook(&["--check", "--report"], &source, &out);
    assert_eq!(report.status.code(), Some(0));
    let mut expected = vec![header()];
    let stale = [State::Stale; 4];
    expected.extend(run(
        Run::Check,
        [jobs(&source, stale), vec![readme()]].concat(),
        true,
    ));
    assert_eq!(records(&report.stdout), expected);
    assert!(!out.exists(), "the check made the output folder");

    // Up to date after a cook; forced, every job is stale.
    assert_eq!(cook(&[], &source, &out).status.code(), Some(0));
    let checked = cook(&["--report", "--check"], &source, &out);
    let fresh = [State::Fresh; 4];
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Check,
        [jobs(&source, fresh), vec![readme()]].concat(),
        true,
    ));
    assert_eq!(records(&checked.stdout), expected);
    let forced = cook(&["--report", "--check", "--force"], &source, &out);
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Check,
        [jobs(&source, stale), vec![readme()]].concat(),
        true,
    ));
    assert_eq!(records(&forced.stdout), expected);
}

#[test]
fn a_failed_cook_s_report_names_its_file_and_marks_its_job_failed() {
    let root = dir("cli-failed");
    let (source, out) = sources(&root);
    assert_eq!(cook(&[], &source, &out).status.code(), Some(0));
    write(&source, "chars/ghost.png", plain(8, 8, [1, 2, 3, 255]));
    // The data folder renamed, so the file is found as `Data/Items.jsonc`.
    std::fs::remove_dir_all(source.join("data")).expect("the old folder goes");
    write(&source, "Data/Items.jsonc", "[1, 2,");

    let failed = cook(&["--report"], &source, &out);
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&failed.stderr), "");
    // The library's cook fails the same way: the group cooked before the
    // failure is stale still, as the cache is written last.
    let error = nadir_cook::cook(
        &source,
        &out,
        &nadir_cook::Options {
            force: false,
            cooker: "test".to_string(),
        },
    )
    .expect_err("not JSON");
    let checked = nadir_cook::check(&source, &out, &Default::default()).expect("a check");
    let state = |name: &str| {
        checked
            .jobs
            .iter()
            .find(|job| job.name == name)
            .map(|job| (job.inputs.clone(), job.kind))
            .expect("the job")
    };
    let record = |name: &str, state_now: State| {
        let (inputs, kind) = state(name);
        Record::Job(cook_report::Job {
            name: name.to_string(),
            kind,
            state: state_now,
            inputs,
        })
    };
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Cook,
        vec![
            Record::Failed {
                // As found, though the error names it lowercased.
                path: Some("Data/Items.jsonc".to_string()),
                message: error.to_string(),
            },
            record("atlas/chars", State::Stale),
            record("atlas/tiles", State::Fresh),
            record("atlas/world", State::Fresh),
            record("data/items", State::Failed),
            readme(),
        ],
        false,
    ));
    assert_eq!(records(&failed.stdout), expected);

    // In lines for people, the error alone.
    let text = cook(&[], &source, &out);
    assert_eq!(text.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&text.stdout), "");
    assert_eq!(
        String::from_utf8_lossy(&text.stderr),
        format!("nadir-cook: {error}\n")
    );
}

#[test]
fn a_failed_table_s_report_marks_its_own_job_not_one_that_refers_to_it() {
    let root = dir("cli-failed-table");
    let (source, out) = (root.join("assets"), root.join("cooked"));
    let id = r#""id": "id", "fields": { "id": { "type": "string" }"#;
    write(&source, "data/a.csv", "id,b\nx,y\n");
    let refers = format!(r#"{{ {id}, "b": {{ "type": "reference", "table": "b" }} }} }}"#);
    write(&source, "data/a.schema.jsonc", refers);
    write(&source, "data/b.csv", "id\ny\ny\n");
    write(&source, "data/b.schema.jsonc", format!("{{ {id} }} }}"));

    let failed = cook(&["--report"], &source, &out);
    assert_eq!(failed.status.code(), Some(1));
    let inputs = |files: &[(&str, Role)]| {
        files
            .iter()
            .map(|&(path, role)| cook_report::Input {
                path: path.to_string(),
                role,
            })
            .collect()
    };
    let job = |name: &str, state, inputs| {
        Record::Job(cook_report::Job {
            name: name.to_string(),
            kind: cook_report::Kind::Data,
            state,
            inputs,
        })
    };
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Cook,
        vec![
            Record::Failed {
                path: Some("data/b.csv".to_string()),
                message: "`data/b.csv`: line 3, column `id`: the id `y` is the one of line 2 too"
                    .to_string(),
            },
            job(
                "data/a",
                State::Stale,
                inputs(&[
                    ("data/a.csv", Role::Data),
                    ("data/a.schema.jsonc", Role::Sidecar),
                    ("data/b.csv", Role::Sidecar),
                    ("data/b.schema.jsonc", Role::Sidecar),
                ]),
            ),
            job(
                "data/b",
                State::Failed,
                inputs(&[
                    ("data/b.csv", Role::Data),
                    ("data/b.schema.jsonc", Role::Sidecar),
                ]),
            ),
        ],
        false,
    ));
    assert_eq!(records(&failed.stdout), expected);
}

#[test]
fn a_check_that_fails_reports_its_failure_alone() {
    let root = dir("cli-check-fails");
    let (source, _) = sources(&root);
    let inside = source.join("cooked");
    let report = cook(&["--check", "--report"], &source, &inside);
    assert_eq!(report.status.code(), Some(1));
    let error = nadir_cook::check(&source, &inside, &Default::default()).expect_err("overlap");
    let mut expected = vec![header()];
    expected.extend(run(
        Run::Check,
        vec![Record::Failed {
            path: None,
            message: error.to_string(),
        }],
        false,
    ));
    assert_eq!(records(&report.stdout), expected);
}

#[test]
fn a_command_line_not_understood_writes_no_report() {
    let root = dir("cli-usage");
    let (source, out) = sources(&root);
    for (args, error) in [
        (
            &["--check", "--watch", "--report"][..],
            "`--check` and `--watch` do not go together",
        ),
        (&["--report", "--fast"][..], "unexpected argument `--fast`"),
    ] {
        let output = cook(args, &source, &out);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "", "{args:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.starts_with(&format!("nadir-cook: {error}\n\nUsage: nadir-cook ")),
            "{stderr}"
        );
    }
    assert!(!out.exists());
}

/// A watch running as a process, its standard output read line by line,
/// stopped when dropped.
struct Watching {
    child: Child,
    lines: Receiver<String>,
}

impl Watching {
    fn start(args: &[&str], source: &Path, out: &Path) -> Self {
        let mut child = Command::new(COOK)
            .arg("--watch")
            .args(args)
            .arg(source)
            .arg(out)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("the watch starts");
        let stdout = child.stdout.take().expect("its output");
        let (send, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// The next line, which must come within a minute, however slow the
    /// machine running the tests.
    fn line(&self) -> String {
        self.lines
            .recv_timeout(Duration::from_secs(60))
            .expect("a line from the watch")
    }

    /// The next run's records, up to its end.
    fn run(&self) -> Vec<Record> {
        let mut run = Vec::new();
        loop {
            let record = cook_report::read(&self.line(), Limits::default()).expect("a record");
            let end = matches!(record, Record::End { .. });
            run.push(record);
            if end {
                return run;
            }
        }
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        // The test is over, whether the watch ended or not.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_watch_reports_a_run_for_each_change() {
    let root = dir("cli-watch");
    let (source, out) = sources(&root);
    // Times long past, so that a file written again shows on any clock.
    age(&source);
    let watch = Watching::start(&["--report", "--force"], &source, &out);
    let read = |line: String| cook_report::read(&line, Limits::default()).expect("a record");
    assert_eq!(read(watch.line()), header());
    let cooked = [State::Cooked; 4];
    assert_eq!(
        watch.run(),
        run(
            Run::Cook,
            [jobs(&source, cooked), vec![readme()]].concat(),
            true
        )
    );

    // Only the first cook is forced: a change cooks its job alone.
    replace(&source, "chars/ghost.png", plain(8, 8, [1, 2, 3, 255]));
    let changed = [State::Cooked, State::Fresh, State::Fresh, State::Fresh];
    assert_eq!(
        watch.run(),
        run(
            Run::Cook,
            [jobs(&source, changed), vec![readme()]].concat(),
            true
        )
    );

    // A cook that fails is reported, and the watch goes on.
    replace(&source, "data/items.jsonc", "[1, 2,");
    // The same error as a cook into another folder gives.
    let error = nadir_cook::cook(&source, &root.join("elsewhere"), &Default::default())
        .expect_err("not JSON");
    let mut failed = jobs(
        &source,
        [State::Fresh, State::Fresh, State::Fresh, State::Failed],
    );
    failed.insert(
        0,
        Record::Failed {
            path: Some("data/items.jsonc".to_string()),
            message: error.to_string(),
        },
    );
    failed.push(readme());
    assert_eq!(watch.run(), run(Run::Cook, failed, false));
    replace(&source, "data/items.jsonc", "[1, 2, 3, 4]");
    let mended = [State::Fresh, State::Fresh, State::Fresh, State::Cooked];
    assert_eq!(
        watch.run(),
        run(
            Run::Cook,
            [jobs(&source, mended), vec![readme()]].concat(),
            true
        )
    );
}

#[test]
fn a_watch_in_lines_for_people_says_how_long_each_cook_took() {
    let root = dir("cli-watch-text");
    let (source, out) = sources(&root);
    age(&source);
    // The first cook, forced, prints what a forced cook prints.
    let forced = cook(&["--force"], &source, &out);
    assert_eq!(forced.status.code(), Some(0));
    let expected: Vec<String> = String::from_utf8_lossy(&forced.stdout)
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(expected.len(), 6, "{expected:?}");
    let watch = Watching::start(&["--force"], &source, &out);
    let lines: Vec<String> = (0..7).map(|_| watch.line()).collect();
    assert_eq!(lines[..6], expected);
    assert!(lines[6].starts_with("cook: cooked in "), "{}", lines[6]);
    assert!(lines[6].ends_with(" s"), "{}", lines[6]);
    assert_eq!(
        watch.line(),
        format!(
            "cook: watching {} every 100 ms; Ctrl+C stops",
            source.display()
        )
    );
    replace(&source, "data/items.jsonc", "[3, 2, 1]");
    let lines: Vec<String> = (0..7).map(|_| watch.line()).collect();
    assert_eq!(
        lines[..5],
        [
            "cook: atlas/chars: up to date".to_string(),
            "cook: atlas/tiles: up to date".to_string(),
            "cook: atlas/world: up to date".to_string(),
            "cook: data/items: cooked".to_string(),
            format!("cook: 1 job cooked, 3 up to date, into {}", out.display()),
        ]
    );
    assert!(lines[5].starts_with("cook: game.kpak: "), "{lines:?}");
    assert!(lines[6].starts_with("cook: cooked in "), "{lines:?}");
    assert!(
        lines[6].ends_with(" s after the change was seen"),
        "{lines:?}"
    );
}

#[test]
fn a_watch_of_a_folder_that_is_not_there_fails_at_once() {
    let root = dir("cli-watch-missing");
    let (source, out) = (root.join("none"), root.join("cooked"));
    let output = cook(&["--watch", "--report"], &source, &out);
    assert_eq!(output.status.code(), Some(1));
    let records = records(&output.stdout);
    let [
        first,
        start,
        Record::Failed {
            path: None,
            message,
        },
        end,
    ] = records.as_slice()
    else {
        panic!("{records:?}");
    };
    assert_eq!(
        (first, start, end),
        (
            &header(),
            &Record::Start { run: Run::Cook },
            &Record::End { ok: false }
        )
    );
    assert!(
        message.starts_with(&format!("could not read `{}`: ", source.display())),
        "{message}"
    );
    assert!(!out.exists());
}
