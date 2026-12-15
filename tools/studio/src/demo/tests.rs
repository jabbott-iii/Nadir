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

//! The demo launched, read, set, stopped and ended: on a stand-in, a
//! program of no dependencies that the tests build as the studio builds a
//! project's demo ([`stand_in`]); and on real Cargo builds of projects of
//! their own. Then the settings sent at launch, the sessions' names, and
//! the crash report read.

use std::env;
use std::num::NonZeroU32;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use nadir::log::Level;
use nadir_codec::Limits;
use nadir_codec::diagnostics::Finding;

use super::session::Entry;
use super::*;

/// The longest a test waits for the demo.
const PATIENCE: Duration = Duration::from_secs(60);

/// The program of the stand-in demo, without its records' lines, which
/// [`stand_in`] adds, made from the codec's own lines.
const STAND_IN: &str = r#"
use std::io::{BufRead, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The longest it runs.
const MOST: Duration = Duration::from_secs(60);

fn escape(text: &str) -> String {
    let mut escaped = String::new();
    for character in text.chars() {
        match character {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            c if (c as u32) < 0x20 => escaped.push_str(&format!("\\u{:04x}", c as u32)),
            c => escaped.push(c),
        }
    }
    escaped
}

fn log(tick: u64, target: &str, message: &str) -> String {
    LOG.replace(TICK, &tick.to_string())
        .replace(TARGET, target)
        .replace(MESSAGE, &escape(message))
}

fn finding(tick: u64) -> String {
    FINDING.replace(TICK, &tick.to_string())
}

fn metrics(tick: u64) -> String {
    METRICS.replace(TICK, &tick.to_string())
}

/// Waits until its standard input ends, or `MOST` passes.
fn wait_for_input() {
    let (sender, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().lock().lines().count();
        let _ = sender.send(());
    });
    let _ = ended.recv_timeout(MOST);
}

/// Writes records, and logs the settings it is sent, until its standard
/// input ends or `MOST` passes.
fn run() {
    let (sender, controls) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    let mut out = std::io::stdout().lock();
    let start = Instant::now();
    let mut runtime = true;
    let mut tick = 1;
    while start.elapsed() < MOST {
        loop {
            match controls.try_recv() {
                Ok(line) => {
                    if line == RUNTIME_OFF.trim_end() {
                        runtime = false;
                    }
                    if out.write_all(log(tick, "stand_in::control", &line).as_bytes()).is_err() {
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                // Its standard input ended.
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        let mut lines = log(tick, "stand_in", &format!("tick {tick}"));
        if runtime {
            lines.push_str(&finding(tick));
        }
        if tick % 10 == 0 {
            lines.push_str(&metrics(tick));
        }
        if out.write_all(lines.as_bytes()).and_then(|()| out.flush()).is_err() {
            return;
        }
        tick += 1;
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let mode = arguments.first().map_or("", String::as_str);
    let mut out = std::io::stdout().lock();
    match mode {
        "garbage" | "newer" => {
            let first = if mode == "garbage" { "hello, studio\n" } else { NEWER };
            let _ = out.write_all(first.as_bytes()).and_then(|()| out.flush());
            wait_for_input();
            return;
        }
        _ => {}
    }
    let assets = std::env::var("NADIR_ASSETS").unwrap_or_default();
    let _ = out.write_all(FIRST.as_bytes());
    let _ = out.write_all(log(0, "stand_in", &format!("the assets are {assets}")).as_bytes());
    match (mode, arguments.get(1)) {
        ("exit", Some(code)) => {
            for tick in 1..=1_000 {
                let _ = out.write_all(log(tick, "stand_in", &format!("record {tick}")).as_bytes());
            }
            let _ = out.flush();
            std::process::exit(code.parse().unwrap_or(1));
        }
        ("crash", Some(report)) => {
            let _ = out.flush();
            let _ = std::fs::write(report, "The stand-in panicked.\nat stand_in.rs\n");
            eprintln!("0.000 ERROR nadir_engine::crash: the game panicked; its crash report is {report}");
            std::process::exit(101);
        }
        ("abort", _) => {
            let _ = out.flush();
            std::process::abort();
        }
        ("run", _) => {
            drop(out);
            run();
        }
        _ => {
            let _ = out.flush();
        }
    }
}
"#;

/// The tick, target and message a record's line is made with, which the
/// stand-in replaces.
const TICK: u64 = 987_654_321;
const TARGET: &str = "sentinel_target";
const MESSAGE: &str = "sentinel message";

/// The check the stand-in's findings name.
const CHECK: &str = "stand_in_check";

/// The stand-in demo's program, which writes the diagnostics channel's
/// lines as a game built with the `diagnostics` feature does, and does
/// what its first argument says:
///
/// - `run`: writes a log record and a `runtime` finding every 10 ms, and
///   metrics every 10 records, until its standard input ends. It logs each
///   setting it is sent back, with the target `stand_in::control`; the
///   `runtime` category switched off stops its findings.
/// - `exit <code>`: writes 1,000 log records, then exits with `code`.
/// - `crash <report>`: writes a crash report at the path `report`, logs on
///   its standard error that it panicked, as the engine does, and exits
///   with 101.
/// - `abort`: aborts.
/// - `garbage`, `newer`: writes a first line that is not the channel's, or
///   is of its next version, then waits for its standard input to end.
/// - nothing: ends.
///
/// Its first log record names the folder `NADIR_ASSETS` names. It never
/// runs for more than 60 s. It has no dependencies, and is built once in a
/// run of the tests as the studio builds a project's demo: a project of
/// its own, in the workspace's `target/tmp/`, whose package is marked as
/// the demo.
pub(crate) fn stand_in() -> PathBuf {
    static PROGRAM: OnceLock<PathBuf> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/tmp/nadir-studio-stand-in");
            let line = |record: &Record| diagnostics::write(record).expect("a line");
            let first = Record::Diagnostics {
                version: diagnostics::VERSION,
                game: "Stand-in".to_string(),
                engine: "nadir test".to_string(),
            };
            let version = format!(":{}", diagnostics::VERSION);
            let newer =
                line(&first).replacen(&version, &format!(":{}", diagnostics::VERSION + 1), 1);
            assert_ne!(newer, line(&first));
            let log = Record::Log(diagnostics::Log {
                tick: TICK,
                level: Level::Info,
                target: TARGET.to_string(),
                message: MESSAGE.to_string(),
            });
            let finding = Record::Finding(Finding {
                tick: TICK,
                category: Category::Runtime,
                check: CHECK.to_string(),
                level: Severity::Warn,
                entity: Some(diagnostics::EntityId {
                    index: 3,
                    generation: NonZeroU32::MIN,
                    save_id: None,
                }),
                count: NonZeroU32::MIN,
                message: format!("a finding at tick {TICK}"),
            });
            let mut metrics = diagnostics::Metrics::default();
            metrics.tick = TICK;
            metrics.frames = 60;
            metrics.ticks = 60;
            metrics.frame_us_mean = 1_000;
            metrics.frame_us_max = 2_000;
            metrics.entities = 3;
            let runtime_off = diagnostics::write_control(&runtime_off()).expect("a line");
            let source = format!(
                "{STAND_IN}\nconst TICK: &str = \"{TICK}\";\nconst TARGET: &str = {TARGET:?};\n\
                 const MESSAGE: &str = {MESSAGE:?};\nconst FIRST: &str = {:?};\n\
                 const NEWER: &str = {newer:?};\nconst LOG: &str = {:?};\n\
                 const FINDING: &str = {:?};\nconst METRICS: &str = {:?};\n\
                 const RUNTIME_OFF: &str = {runtime_off:?};\n",
                line(&first),
                line(&log),
                line(&finding),
                line(&Record::Metrics(metrics)),
            );
            write_project(&root, "nadir-stand-in", &source);
            // Its sessions of earlier runs of the tests.
            let _ = fs::remove_dir_all(Project::new(&root).sessions());
            let mut demo = Demo::new(Launcher::Find);
            demo.follow(Some(&root));
            demo.launch();
            wait(&mut demo, "stand-in's build", ended);
            assert!(
                matches!(&demo.stage, Stage::Ended(ending) if ending.code == Some(0)),
                "the stand-in did not build and run: {}, {:?}",
                demo.light().1,
                demo.errors
            );
            demo.program.clone().expect("the stand-in's program")
        })
        .clone()
}

/// The setting that switches the runtime category off, as the tests send
/// it.
fn runtime_off() -> Control {
    Control::Category {
        category: Category::Runtime,
        on: false,
        level: Severity::Info,
    }
}

/// Writes the project at `root` of one package, `name`, marked as its
/// demo, whose program is `source`; files whose bytes are already there
/// are left, so that Cargo builds it again only when it changed.
fn write_project(root: &Path, name: &str, source: &str) {
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n\
         [features]\ndiagnostics = []\n\n[package.metadata.nadir]\ndemo = true\n\n[workspace]\n"
    );
    fs::create_dir_all(root.join("src")).expect("src");
    for (path, text) in [
        (root.join("Cargo.toml"), manifest.as_str()),
        (root.join("src/main.rs"), source),
    ] {
        if fs::read_to_string(&path).ok().as_deref() != Some(text) {
            fs::write(&path, text).expect("written");
        }
    }
}

/// A fresh project folder for the test `name`.
fn folder(name: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("nadir-studio-demo-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("a folder");
    folder
}

/// A demo of the stand-in run with `arguments`, on the project `root`.
fn demo(root: &Path, arguments: &[&str]) -> Demo {
    let arguments = arguments.iter().map(OsString::from).collect();
    let mut demo = Demo::new(Launcher::Program(stand_in(), arguments));
    demo.follow(Some(root));
    demo
}

/// Polls `demo` until `done` holds, or fails after [`PATIENCE`].
fn wait(demo: &mut Demo, what: &str, mut done: impl FnMut(&Demo) -> bool) {
    let start = Instant::now();
    loop {
        demo.poll();
        if done(demo) {
            return;
        }
        assert!(
            start.elapsed() < PATIENCE,
            "no {what} in {PATIENCE:?}: the demo is at {}, its errors {:?}",
            demo.light().1,
            demo.errors
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn ended(demo: &Demo) -> bool {
    matches!(demo.stage, Stage::Ended(_) | Stage::Failed(_))
}

/// The messages of the live session's log records of `target`.
fn messages<'a>(demo: &'a Demo, target: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    demo.live.entries().filter_map(move |entry| match entry {
        Entry::Log(log) if log.target == target => Some(log.message.as_str()),
        _ => None,
    })
}

fn control_line(control: &Control) -> String {
    diagnostics::write_control(control)
        .expect("a control's line")
        .trim_end()
        .to_string()
}

#[test]
fn the_demo_runs_on_the_project_s_files_and_takes_its_settings_live() {
    let root = folder("live");
    let mut demo = demo(&root, &["run"]);
    assert_eq!(demo.light(), (Light::Idle, "demo stopped"));
    demo.launch();
    assert_eq!(demo.light(), (Light::Ok, "demo running"));
    assert!(demo.is_running());
    let studio = control_line(&Control::Studio {
        version: diagnostics::VERSION,
        studio: concat!("nadir-studio ", env!("CARGO_PKG_VERSION")).to_string(),
    });
    wait(&mut demo, "studio's first line", |demo| {
        messages(demo, "stand_in::control").any(|line| line == studio)
    });
    assert_eq!(
        demo.live.game,
        Some(("Stand-in".to_string(), "nadir test".to_string()))
    );
    let cooked = Project::new(&root).cooked();
    assert_eq!(
        messages(&demo, "stand_in").next(),
        Some(format!("the assets are {}", cooked.display()).as_str())
    );
    // Its findings name a check, which the settings list.
    wait(&mut demo, "finding", |demo| {
        demo.settings.checks.contains_key(CHECK)
    });
    wait(&mut demo, "metrics", |demo| !demo.live.metrics.is_empty());

    // The runtime category switched off: its findings stop.
    demo.settings.categories[0].0 = false;
    let off = demo.settings.category(0).expect("runtime's setting");
    assert_eq!(off, runtime_off());
    let off_line = control_line(&off);
    demo.send(off);
    wait(&mut demo, "setting's echo", |demo| {
        messages(demo, "stand_in::control").any(|line| line == off_line)
    });
    let echoed = demo
        .live
        .entries()
        .position(|entry| matches!(entry, Entry::Log(log) if log.message == off_line))
        .expect("echoed");
    wait(&mut demo, "20 ticks more", |demo| {
        demo.live.entries().len() > echoed + 20
    });
    let after: Vec<&Entry> = demo.live.entries().skip(echoed).collect();
    assert!(
        after.iter().all(|entry| matches!(entry, Entry::Log(_))),
        "{after:?}"
    );
    assert_eq!(demo.unsent, 0);

    // Stopped: the session saved, which reopens with what the live one
    // read, and more if the reader read on before it was stopped.
    demo.stop();
    assert!(matches!(demo.stage, Stage::Stopped));
    assert_eq!(demo.light(), (Light::Idle, "demo stopped"));
    assert!(!demo.is_running());
    let name = demo.live_name.clone().expect("a session's file");
    // This run's own file is not listed again.
    demo.list_sessions();
    assert!(demo.sessions.is_empty(), "{:?}", demo.sessions);
    demo.open(Some(&name));
    wait(&mut demo, "saved session", |demo| {
        demo.opened
            .as_ref()
            .is_some_and(|opened| opened.session.ended.is_some())
    });
    let opened = demo.opened.as_ref().expect("opened");
    assert_eq!(opened.session.ended, Some(None));
    assert_eq!(opened.session.game, demo.live.game);
    let live: Vec<&Entry> = demo.live.entries().collect();
    let saved: Vec<&Entry> = opened.session.entries().take(live.len()).collect();
    assert_eq!(saved, live);
    // The live one again.
    demo.open(None);
    assert!(demo.opened.is_none());
    // Launched again, the first run is listed, and the new one is not.
    demo.launch();
    assert!(demo.is_running());
    let second = demo.live_name.clone().expect("a session's file");
    assert_ne!(second, name);
    assert_eq!(demo.sessions, std::slice::from_ref(&name));
    demo.stop();
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_demo_that_ends_by_itself_is_read_to_its_end() {
    let root = folder("exit");
    let mut demo = demo(&root, &["exit", "0"]);
    demo.launch();
    wait(&mut demo, "end", ended);
    let Stage::Ended(ending) = &demo.stage else {
        panic!("the demo did not end by itself: {}", demo.light().1);
    };
    assert_eq!(ending.code, Some(0));
    assert_eq!(demo.light(), (Light::Idle, "demo ended"));
    // The assets' line, and a thousand records.
    assert_eq!(demo.live.entries().len(), 1_001);
    assert_eq!(demo.live.ended, Some(None));
    let saved = fs::read_to_string(
        Project::new(&root)
            .sessions()
            .join(demo.live_name.as_deref().expect("saved")),
    )
    .expect("the session's file");
    assert_eq!(saved.lines().count(), 1_002);

    let mut demo = self::demo(&root, &["exit", "3"]);
    demo.launch();
    wait(&mut demo, "end", ended);
    assert!(matches!(&demo.stage, Stage::Ended(ending) if ending.code == Some(3)));
    assert_eq!(demo.light(), (Light::Error, "demo failed"));
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_crash_s_report_is_read_from_the_path_the_engine_logs() {
    let root = folder("crash");
    let report = root.join("crash.txt");
    let mut demo = demo(&root, &["crash", &report.to_string_lossy()]);
    demo.launch();
    wait(&mut demo, "end", ended);
    assert!(matches!(&demo.stage, Stage::Ended(ending) if ending.code == Some(101)));
    assert_eq!(
        demo.crash,
        Some(Crash {
            path: report.clone(),
            text: Ok("The stand-in panicked.\nat stand_in.rs\n".to_string()),
        })
    );
    assert_eq!(demo.light(), (Light::Error, "demo crashed"));
    assert!(
        demo.errors
            .iter()
            .any(|line| line.ends_with(&format!("{CRASH_LINE}{}", report.display())))
    );
    // A launch again forgets it.
    demo.launch();
    assert_eq!(demo.crash, None);
    demo.stop();
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_demo_ended_by_the_system_is_reported() {
    let root = folder("abort");
    let mut demo = demo(&root, &["abort"]);
    demo.launch();
    wait(&mut demo, "end", ended);
    let Stage::Ended(ending) = &demo.stage else {
        panic!("the demo did not end by itself: {}", demo.light().1);
    };
    // A signal where there are signals, or else an abort's code.
    let expected = match ending.code {
        None => "demo killed",
        Some(code) => {
            assert_ne!(code, 0);
            "demo failed"
        }
    };
    assert_eq!(demo.light(), (Light::Error, expected));
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_demo_whose_first_line_is_not_the_channel_s_is_stopped() {
    let root = folder("garbage");
    let mut demo = demo(&root, &["garbage"]);
    demo.launch();
    wait(&mut demo, "failure", ended);
    let Stage::Failed(why) = &demo.stage else {
        panic!("the demo was not stopped: {}", demo.light().1);
    };
    assert!(
        why.starts_with(
            "The studio stopped the demo: its first line is not the diagnostics channel's: "
        ),
        "{why}"
    );
    assert_eq!(demo.light(), (Light::Error, "demo failed"));

    let mut demo = self::demo(&root, &["newer"]);
    demo.launch();
    wait(&mut demo, "failure", ended);
    assert!(
        matches!(&demo.stage, Stage::Failed(why) if why.contains("the demo writes version 2 of the diagnostics channel")),
        "{}",
        demo.light().1
    );
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_demo_that_cannot_start_or_has_no_project_says_why() {
    let mut demo = Demo::new(Launcher::None);
    demo.launch();
    assert!(
        matches!(&demo.stage, Stage::Failed(why) if why == "open a project first, to launch its demo")
    );
    let root = folder("none");
    demo.follow(Some(&root));
    assert!(matches!(demo.stage, Stage::Idle));
    demo.launch();
    assert!(matches!(&demo.stage, Stage::Failed(why) if why == "this studio runs no demo"));

    let missing = root.join("no-such-program");
    let mut demo = Demo::new(Launcher::Program(missing.clone(), Vec::new()));
    demo.follow(Some(&root));
    demo.launch();
    assert!(
        matches!(&demo.stage, Stage::Failed(why) if why.starts_with(&format!("`{}` cannot be started: ", missing.display()))),
        "{}",
        demo.light().1
    );
    // A project with no manifest and no shipped demo, found as the studio
    // finds one.
    let mut demo = Demo::new(Launcher::Find);
    demo.follow(Some(&root));
    demo.launch();
    assert!(
        matches!(&demo.stage, Stage::Failed(why) if why.starts_with("the project has no `Cargo.toml`")),
        "{}",
        demo.light().1
    );
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn another_project_stops_the_demo_and_forgets_its_records() {
    let root = folder("follow");
    let mut demo = demo(&root, &["run"]);
    demo.launch();
    wait(&mut demo, "records", |demo| demo.live.entries().len() > 0);
    let other = folder("follow-other");
    demo.follow(Some(&other));
    assert!(matches!(demo.stage, Stage::Idle));
    assert_eq!(demo.live.entries().len(), 0);
    assert_eq!(demo.live_name, None);
    assert!(demo.sessions.is_empty());
    // Back on the first, its session is listed.
    demo.follow(Some(&root));
    assert_eq!(demo.sessions.len(), 1);
    fs::remove_dir_all(&root).expect("removed");
    fs::remove_dir_all(&other).expect("removed");
}

/// A project of one package, marked as its demo, whose program writes
/// `lines`.
fn cargo_project(root: &Path, lines: &str) {
    let source = format!("fn main() {{\n    print!(\"{{}}\", {lines:?});\n}}\n");
    write_project(root, "tiny-demo", &source);
}

/// The real Cargo, as the studio runs it: lists the project's packages,
/// builds the one marked, and runs its program.
#[test]
fn cargo_builds_the_package_marked_and_its_program_runs() {
    let root = folder("cargo");
    let first = diagnostics::write(&Record::Diagnostics {
        version: diagnostics::VERSION,
        game: "Tiny".to_string(),
        engine: "nadir test".to_string(),
    })
    .expect("a line");
    let log = diagnostics::write(&Record::Log(diagnostics::Log {
        tick: 1,
        level: Level::Warn,
        target: "tiny".to_string(),
        message: "built by Cargo".to_string(),
    }))
    .expect("a line");
    cargo_project(&root, &format!("{first}{log}"));
    let mut demo = Demo::new(Launcher::Find);
    demo.follow(Some(&root));
    demo.launch();
    assert!(matches!(demo.stage, Stage::Finding { .. }));
    assert_eq!(demo.light(), (Light::Busy, "demo building"));
    wait(&mut demo, "end", ended);
    assert!(
        matches!(&demo.stage, Stage::Ended(ending) if ending.code == Some(0)),
        "{}: {:?}, {:?}",
        demo.light().1,
        demo.errors,
        match &demo.stage {
            Stage::Failed(why) => why.as_str(),
            _ => "",
        }
    );
    let program = demo.program.clone().expect("the program built");
    // Cargo names the program by its real path, which on macOS is not the
    // temporary folder's: `/var` there is a link to `/private/var`.
    let program = fs::canonicalize(program).expect("the program is there");
    let root_found = fs::canonicalize(&root).expect("the folder is there");
    assert!(program.starts_with(root_found.join("target").join("release")));
    assert_eq!(
        demo.live.game,
        Some(("Tiny".to_string(), "nadir test".to_string()))
    );
    assert!(messages(&demo, "tiny").eq(["built by Cargo"]));
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_build_that_fails_says_so() {
    let root = folder("cargo-fails");
    cargo_project(&root, "");
    fs::write(root.join("src/main.rs"), "fn main() { not rust }\n").expect("written");
    let mut demo = Demo::new(Launcher::Find);
    demo.follow(Some(&root));
    demo.launch();
    wait(&mut demo, "failure", ended);
    assert!(
        matches!(&demo.stage, Stage::Failed(why) if why.starts_with("the demo's build failed")),
        "{}",
        demo.light().1
    );
    assert!(demo.errors.iter().any(|line| line.contains("error")));
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_launch_sends_the_studio_s_line_then_the_settings_changed() {
    let mut settings = Settings::default();
    let studio = Control::Studio {
        version: diagnostics::VERSION,
        studio: concat!("nadir-studio ", env!("CARGO_PKG_VERSION")).to_string(),
    };
    assert_eq!(settings.controls(), std::slice::from_ref(&studio));
    settings.categories[3] = (true, 0);
    settings.log = Some(3);
    settings.checks.insert("on".to_string(), true);
    settings.checks.insert("off".to_string(), false);
    assert_eq!(
        settings.controls(),
        [
            studio,
            Control::Category {
                category: Category::Timing,
                on: true,
                level: Severity::Error
            },
            Control::LogLevel(Level::Debug),
            Control::Check {
                name: "off".to_string(),
                on: false
            },
        ]
    );
    // Each reads back as the demo reads it.
    for control in settings.controls() {
        let line = diagnostics::write_control(&control).expect("a line");
        assert_eq!(
            diagnostics::read_control(line.trim_end(), Limits::default()),
            Ok(control)
        );
    }
    assert_eq!(settings.category(Category::ALL.len()), None);
    settings.log = None;
    assert_eq!(settings.log_level(), None);
}

#[test]
fn a_session_is_named_for_its_launch_in_utc() {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_280_867);
    assert_eq!(session_name(time, 0), "2026-12-14_20-41-07.jsonl");
    assert_eq!(session_name(time, 1), "2026-12-14_20-41-07.jsonl");
    assert_eq!(session_name(time, 2), "2026-12-14_20-41-07-2.jsonl");

    let root = folder("names");
    let sessions = Project::new(&root).sessions();
    let (first, _) = new_session_file(&sessions, time).expect("made");
    let (second, _) = new_session_file(&sessions, time).expect("made");
    assert_eq!(first, "2026-12-14_20-41-07.jsonl");
    assert_eq!(second, "2026-12-14_20-41-07-2.jsonl");
    // Listed newest first; other files and folders are not sessions.
    let later = SystemTime::UNIX_EPOCH + Duration::from_secs(1_797_280_868);
    new_session_file(&sessions, later).expect("made");
    fs::write(sessions.join("notes.txt"), "").expect("written");
    fs::write(sessions.join(".hidden.jsonl"), "").expect("written");
    fs::create_dir_all(sessions.join("folder.jsonl")).expect("made");
    let mut demo = Demo::new(Launcher::None);
    demo.follow(Some(&root));
    assert_eq!(
        demo.sessions,
        [
            "2026-12-14_20-41-08.jsonl",
            "2026-12-14_20-41-07.jsonl",
            "2026-12-14_20-41-07-2.jsonl"
        ]
    );
    // Only a name in the folder opens.
    for name in ["../notes.jsonl", "notes.txt", "/etc/passwd"] {
        demo.open(Some(name));
        let opened = demo.opened.as_ref().expect("opened");
        assert_eq!(
            opened.session.ended,
            Some(Some("it is not a session's file".to_string()))
        );
    }
    demo.open(Some("2026-12-14_20-41-09.jsonl"));
    assert!(
        demo.opened
            .as_ref()
            .and_then(|opened| opened.session.ended.clone())
            .flatten()
            .is_some_and(|why| why.starts_with("it cannot be opened: "))
    );
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn a_crash_report_is_read_within_its_limit() {
    let root = folder("report");
    let report = root.join("report.txt");
    assert!(read_crash(&report).is_err_and(|why| why.starts_with("it cannot be opened: ")));
    assert_eq!(read_crash(&root), Err("it is not a file".to_string()));
    fs::write(&report, b"panicked at \xff\n").expect("written");
    assert_eq!(
        read_crash(&report),
        Ok("panicked at \u{fffd}\n".to_string())
    );
    let most = usize::try_from(MAX_CRASH_BYTES).expect("small");
    fs::write(&report, vec![b'a'; most]).expect("written");
    assert_eq!(read_crash(&report).map(|text| text.len()), Ok(most));
    fs::write(&report, vec![b'a'; most + 1]).expect("written");
    assert_eq!(
        read_crash(&report),
        Err("it is longer than 1024 KiB, the most the studio reads".to_string())
    );
    fs::remove_dir_all(&root).expect("removed");
}

#[test]
fn the_last_errors_are_kept() {
    let mut errors = VecDeque::new();
    for line in 0..MAX_ERRORS + 2 {
        keep(&mut errors, line.to_string());
    }
    assert_eq!(errors.len(), MAX_ERRORS);
    assert_eq!(errors.front().map(String::as_str), Some("2"));
}
