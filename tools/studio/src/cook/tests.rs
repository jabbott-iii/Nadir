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

//! The cook's report as the reader takes it, the cook's state as the
//! studio shows it, and the real cook, run on a project of its own.

use std::io::Cursor;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use nadir_codec::atlas;
use nadir_codec::cook_report::{Kind, Record, Run};

use super::*;
use crate::catalog::AssetKind;
use crate::import;

const HEADER: &str = r#"{"type":"report","version":1,"cook":"nadir-cook 0.5.0"}"#;

/// The events `read_report` sends for `output`, its last `Ended` included.
fn events(output: impl BufRead) -> Vec<Event> {
    let (sender, receiver) = mpsc::sync_channel(CHANNEL);
    read_report(output, &sender);
    drop(sender);
    receiver.iter().collect()
}

/// A fresh folder for the test `name`.
fn folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("nadir-studio-cook-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

#[test]
fn each_line_of_the_report_is_its_record_then_the_output_ends() {
    let output = format!(
        "{HEADER}\n{{\"type\":\"start\",\"run\":\"cook\"}}\r\n{{\"type\":\"end\",\"ok\":true}}"
    );
    let events = events(Cursor::new(output));
    assert_eq!(events.len(), 4);
    assert!(matches!(
        &events[0],
        Event::Record { line: 1, record: Record::Report { version: 1, cook } }
            if cook == "nadir-cook 0.5.0"
    ));
    assert!(matches!(
        &events[1],
        Event::Record {
            line: 2,
            record: Record::Start { run: Run::Cook }
        }
    ));
    assert!(matches!(
        &events[2],
        Event::Record {
            line: 3,
            record: Record::End { ok: true }
        }
    ));
    assert!(matches!(&events[3], Event::Ended(None)));
}

#[test]
fn no_output_is_only_its_end() {
    let events = events(Cursor::new(""));
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], Event::Ended(None)));
}

#[test]
fn a_line_that_is_not_utf8_or_not_a_record_is_refused() {
    let mut output = b"\xff\xfe\n".to_vec();
    output.extend_from_slice(b"{\"type\":\"start\",\"run\":\"bake\"}\n");
    output.extend_from_slice(b"\n");
    let events = events(Cursor::new(output));
    assert_eq!(events.len(), 4);
    assert!(matches!(
        &events[0],
        Event::Refused {
            line: 1,
            why: Refusal::NotUtf8
        }
    ));
    let expected = cook_report::read("{\"type\":\"start\",\"run\":\"bake\"}", Limits::default())
        .expect_err("not a run");
    assert!(matches!(
        &events[1],
        Event::Refused { line: 2, why: Refusal::Record(error) } if *error == expected
    ));
    assert!(matches!(
        &events[2],
        Event::Refused {
            line: 3,
            why: Refusal::Record(_)
        }
    ));
    assert!(matches!(&events[3], Event::Ended(None)));
}

#[test]
fn a_line_longer_than_the_format_s_bound_is_passed_over_to_its_end() {
    // The longest line and its `\r\n` are read whole; one byte more is too
    // long, and so is a longer line with no line break.
    let most = cook_report::MAX_LINE_BYTES + 2;
    let mut output = vec![b' '; most + 1];
    output.extend_from_slice(b"x\n");
    output.extend_from_slice(HEADER.as_bytes());
    output.push(b'\n');
    output.extend(std::iter::repeat_n(b' ', most + 5));
    let events = events(Cursor::new(output));
    assert_eq!(events.len(), 4);
    assert!(matches!(
        &events[0],
        Event::Refused {
            line: 1,
            why: Refusal::TooLong
        }
    ));
    assert!(matches!(
        &events[1],
        Event::Record {
            line: 2,
            record: Record::Report { version: 1, .. }
        }
    ));
    assert!(matches!(
        &events[2],
        Event::Refused {
            line: 3,
            why: Refusal::TooLong
        }
    ));
    assert!(matches!(&events[3], Event::Ended(None)));
}

#[test]
fn a_line_of_the_longest_length_is_read() {
    // A record padded with spaces to the longest line, then `\r\n`: read
    // whole, and refused only if the record is.
    let mut line = HEADER.as_bytes().to_vec();
    line.resize(cook_report::MAX_LINE_BYTES, b' ');
    line.extend_from_slice(b"\r\n");
    let events = events(Cursor::new(line));
    assert_eq!(events.len(), 2);
    assert!(matches!(
        &events[0],
        Event::Record {
            line: 1,
            record: Record::Report { version: 1, .. }
        }
    ));
}

/// An output that fails after its first line.
struct Failing(Option<&'static [u8]>);

impl Read for Failing {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.take() {
            Some(bytes) => {
                buffer[..bytes.len()].copy_from_slice(bytes);
                Ok(bytes.len())
            }
            None => Err(io::Error::other("the pipe broke")),
        }
    }
}

#[test]
fn an_output_that_cannot_be_read_ends_with_why() {
    let events = events(BufReader::new(Failing(Some(
        b"{\"type\":\"end\",\"ok\":true}\n",
    ))));
    assert_eq!(events.len(), 2);
    assert!(matches!(&events[0], Event::Record { line: 1, .. }));
    assert!(matches!(
        &events[1],
        Event::Ended(Some(why)) if why == "its output cannot be read: the pipe broke"
    ));
}

#[test]
fn the_reader_stops_when_the_studio_stops_listening() {
    let (sender, receiver) = mpsc::sync_channel(1);
    drop(receiver);
    // It returns, rather than waiting on a channel nobody empties.
    read_report(Cursor::new(format!("{HEADER}\n{HEADER}\n")), &sender);
}

#[test]
fn the_reader_waits_on_a_full_channel() {
    let (sender, receiver) = mpsc::sync_channel(1);
    let output = format!("{HEADER}\n{HEADER}\n{HEADER}\n");
    let reader = thread::spawn(move || read_report(Cursor::new(output), &sender));
    let lines: Vec<u64> = receiver
        .iter()
        .filter_map(|event| match event {
            Event::Record { line, .. } => Some(line),
            _ => None,
        })
        .collect();
    reader.join().expect("the reader ended");
    assert_eq!(lines, [1, 2, 3]);
}

#[test]
fn the_program_is_the_cook() {
    let program = program();
    let name = program.file_name().expect("a name");
    assert_eq!(
        name.to_str(),
        Some(format!("nadir-cook{}", env::consts::EXE_SUFFIX).as_str())
    );
}

#[test]
fn a_cook_with_no_project_or_no_assets_is_idle() {
    let root = folder("idle");
    let mut cook = Cook::new(None);
    assert_eq!(cook.status, Status::NoProject);
    assert_eq!(cook.light(), (Light::Idle, "cook idle"));
    // Whether the project changed.
    assert!(!cook.follow(None));
    assert!(cook.follow(Some(&root)));
    assert!(!cook.follow(Some(&root)));
    assert_eq!(cook.status, Status::NoAssets);
    assert_eq!(cook.light(), (Light::Idle, "cook idle: no assets folder"));
    assert_eq!(cook.project().map(Project::root), Some(root.as_path()));
    assert!(cook.follow(None));
    assert_eq!(cook.status, Status::NoProject);
    assert!(cook.project().is_none());
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_cook_that_cannot_start_says_why() {
    let root = folder("unstarted");
    fs::create_dir(root.join(project::ASSETS)).expect("assets");
    let mut cook = Cook::new(None);
    cook.follow(Some(&root));
    assert_eq!(
        cook.status,
        Status::NotStarted("this studio runs no cook".to_string())
    );
    assert_eq!(cook.light(), (Light::Error, "cook not started"));
    let missing = root.join("no-cook-here");
    let mut cook = Cook::new(Some(missing.clone()));
    cook.follow(Some(&root));
    let Status::NotStarted(why) = &cook.status else {
        panic!("started a cook that is not there: {:?}", cook.status);
    };
    let error = Command::new(&missing).spawn().expect_err("not there");
    assert_eq!(
        why,
        &format!(
            "`{}` cannot be started: {error}; build it with `cargo xtask cook`, or put it \
             beside the studio",
            missing.display()
        )
    );
    // Polling a cook that did not start does nothing.
    cook.poll();
    assert_eq!(cook.report.phase, Phase::Waiting);
    fs::remove_dir_all(&root).expect("removed");
}

/// A cook marked started, whose report is `lines`.
fn reported(lines: &str) -> Cook {
    let mut cook = Cook::new(None);
    cook.status = Status::Started;
    for event in events(Cursor::new(lines.to_string())) {
        if !matches!(event, Event::Ended(_)) {
            cook.report.take(event);
        }
    }
    cook
}

const JOB: &str = r#"{"type":"job","name":"atlas/sprites","kind":"atlas","state":"STATE","inputs":[{"path":"sprites/rock.png","role":"image"}]}"#;

#[test]
fn the_light_follows_the_report() {
    assert_eq!(reported("").light(), (Light::Busy, "cook running"));
    let start = format!("{HEADER}\n{{\"type\":\"start\",\"run\":\"cook\"}}\n");
    assert_eq!(reported(&start).light(), (Light::Busy, "cook running"));
    let run = |state: &str, ok: bool| {
        format!(
            "{start}{}\n{{\"type\":\"end\",\"ok\":{ok}}}\n",
            JOB.replace("STATE", state)
        )
    };
    assert_eq!(
        reported(&run("cooked", true)).light(),
        (Light::Ok, "cook up to date")
    );
    assert_eq!(
        reported(&run("fresh", true)).light(),
        (Light::Ok, "cook up to date")
    );
    assert_eq!(
        reported(&run("stale", true)).light(),
        (Light::Busy, "cook stale")
    );
    assert_eq!(
        reported(&run("failed", false)).light(),
        (Light::Error, "cook failed")
    );
    assert_eq!(
        reported(&format!("{HEADER}\n{{\"type\":\"end\",\"ok\":true}}\n")).light(),
        (Light::Busy, "cook running"),
        "an end with no run is passed over"
    );
    assert_eq!(
        reported("{\"type\":\"start\",\"run\":\"cook\"}\n").light(),
        (Light::Error, "cook report unreadable")
    );
    let mut stopped = reported(&run("cooked", true));
    stopped
        .report
        .ended("it ended with exit status: 1".to_string());
    assert_eq!(stopped.light(), (Light::Error, "cook stopped"));
}

/// Takes in the cook's report until `done` holds, for at most a minute.
fn wait(cook: &mut Cook, what: &str, done: impl Fn(&Cook) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(cook) {
        assert!(
            Instant::now() < deadline,
            "waited a minute for {what}: {:?}, {:?}, {:?}",
            cook.status,
            cook.report.phase,
            cook.report.last
        );
        assert!(
            cook.process.is_some(),
            "the cook stopped while waiting for {what}: {:?}",
            cook.report.phase
        );
        thread::sleep(Duration::from_millis(20));
        cook.poll();
    }
}

/// The workspace's own asset at `path`.
fn workspace_asset(path: &str) -> PathBuf {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets")).join(path)
}

/// The real cook, as `cargo xtask cook` builds it, on a project of one
/// sprite: its first run, an imported PNG cooked into the atlas, then a
/// data file that fails, and its stop.
#[test]
fn the_cook_cooks_a_project_an_import_and_reports_a_failure() {
    let program = program();
    assert!(
        program.is_file(),
        "`{}` is not built: run `cargo xtask cook`",
        program.display()
    );
    let root = folder("project");
    let project = Project::new(&root);
    fs::create_dir_all(project.assets().join("sprites")).expect("sprites");
    fs::copy(
        workspace_asset("sprites/rock.png"),
        project.assets().join("sprites/rock.png"),
    )
    .expect("copied");

    let mut cook = Cook::new(Some(program));
    cook.follow(Some(&root));
    assert_eq!(cook.status, Status::Started);
    wait(&mut cook, "the first run", |cook| {
        cook.report.last.is_some()
    });
    let run = cook.report.last.as_ref().expect("a run");
    assert!(run.ok, "the first run failed: {run:?}");
    assert_eq!(run.run, Run::Cook);
    assert_eq!(cook.runs, 1);
    assert_eq!(cook.report.phase, Phase::Watching);
    assert!(
        cook.report
            .cook
            .as_deref()
            .is_some_and(|cook| cook.starts_with("nadir-cook "))
    );
    assert_eq!(cook.light(), (Light::Ok, "cook up to date"));
    assert_eq!(
        cook.catalog.of_kind(AssetKind::Sprite),
        ["sprites/rock.png"]
    );
    assert_eq!(cook.problems, []);
    assert!(cook.package.is_some_and(|bytes| bytes > 0));

    // An imported PNG is cooked into its folder's atlas.
    let imported = import::import(
        &workspace_asset("sprites/tree.png"),
        &project.assets(),
        "Sprites/Flower.png",
    )
    .expect("imported");
    assert_eq!(imported.as_str(), "sprites/flower.png");
    wait(&mut cook, "the import's run", |cook| {
        cook.report.last.as_ref().is_some_and(|run| {
            run.jobs.iter().any(|job| {
                job.name == "atlas/sprites"
                    && job.kind == Kind::Atlas
                    && job.state == State::Cooked
                    && job
                        .inputs
                        .iter()
                        .any(|input| input.path == "sprites/flower.png")
            })
        })
    });
    assert_eq!(
        cook.catalog.of_kind(AssetKind::Sprite),
        ["sprites/flower.png", "sprites/rock.png"]
    );
    // One run or more since, as the watcher saw the import's writes.
    assert!(cook.runs >= 2, "{} runs", cook.runs);
    let bytes = fs::read(project.cooked().join("atlas/sprites.kbj")).expect("the atlas");
    let atlas = atlas::parse(&bytes, Limits::default()).expect("an atlas");
    let names: Vec<&str> = atlas
        .sprites
        .iter()
        .map(|sprite| sprite.name.as_str())
        .collect();
    assert_eq!(names, ["sprites/flower", "sprites/rock"]);

    // A data file that is not JSON fails the run, which names it; written
    // under a name the cook passes over, then renamed, so that the cook
    // sees it whole.
    let data = project.assets().join("data");
    fs::create_dir_all(&data).expect("data");
    fs::write(data.join(".bad.jsonc"), "{").expect("written");
    fs::rename(data.join(".bad.jsonc"), data.join("bad.jsonc")).expect("renamed");
    wait(&mut cook, "the failed run", |cook| {
        cook.report.last.as_ref().is_some_and(|run| !run.ok)
    });
    let run = cook.report.last.as_ref().expect("a run");
    let failure = run.failure.as_ref().expect("a failure");
    assert_eq!(failure.path.as_deref(), Some("data/bad.jsonc"));
    assert!(!failure.message.is_empty());
    let job = run
        .jobs
        .iter()
        .find(|job| job.name == "data/bad")
        .expect("the data file's job");
    assert_eq!(job.state, State::Failed);
    assert_eq!(cook.light(), (Light::Error, "cook failed"));
    assert_eq!(cook.catalog.of_kind(AssetKind::Data), ["data/bad.jsonc"]);
    assert_eq!(cook.report.phase, Phase::Watching);

    // Fixed, it cooks again.
    fs::write(data.join(".bad.jsonc"), "{ \"good\": true }").expect("written");
    fs::rename(data.join(".bad.jsonc"), data.join("bad.jsonc")).expect("renamed");
    wait(&mut cook, "the fixed run", |cook| {
        cook.report.last.as_ref().is_some_and(|run| run.ok)
    });
    assert_eq!(cook.light(), (Light::Ok, "cook up to date"));

    cook.stop();
    assert!(cook.process.is_none());
    // Stopping a stopped cook does nothing.
    cook.stop();
    drop(cook);
    fs::remove_dir_all(&root).expect("removed");
}

/// A cook stopped by restarting it, or by following another project,
/// starts again from an empty report.
#[test]
fn restarting_the_cook_starts_its_report_again() {
    let program = program();
    assert!(
        program.is_file(),
        "`{}` is not built: run `cargo xtask cook`",
        program.display()
    );
    let root = folder("restart");
    fs::create_dir(root.join(project::ASSETS)).expect("assets");
    let mut cook = Cook::new(Some(program));
    cook.follow(Some(&root));
    wait(&mut cook, "the first run", |cook| {
        cook.report.last.is_some()
    });
    cook.restart();
    assert_eq!(cook.status, Status::Started);
    assert!(cook.report.last.is_none());
    assert_eq!(cook.report.phase, Phase::Waiting);
    wait(&mut cook, "the run after the restart", |cook| {
        cook.report.last.is_some()
    });
    // The same project again changes nothing.
    cook.follow(Some(&root));
    assert!(cook.report.last.is_some());
    cook.follow(None);
    assert!(cook.process.is_none());
    assert_eq!(cook.status, Status::NoProject);
    fs::remove_dir_all(&root).expect("removed");
}
