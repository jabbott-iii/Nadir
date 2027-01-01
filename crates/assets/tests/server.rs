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

//! The asset server on real files, with made-up asset types.

use std::collections::HashMap;
use std::fs;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use nadir_assets::{
    Asset, AssetError, AssetPath, AssetServer, DecodeCtx, FinalizeCtx, Handle, LoadState,
    OnFailure, Scope, Source,
};
use nadir_core::log;

/// Text, uppercased when it is finalized, with `?` as its placeholder.
#[derive(Debug, PartialEq)]
struct Text(String);

/// What the asset types did: a resource the context must hold.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    /// The paths finalized, in order.
    finalized: Vec<String>,
    /// How many assets and placeholders were released.
    released: u32,
}

impl Asset for Text {
    type Decoded = String;
    const EXTENSIONS: &'static [&'static str] = &["txt", "text"];

    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<String, AssetError> {
        assert!(ctx.path().ends_with(".txt") || ctx.path().ends_with(".text"));
        String::from_utf8(bytes.to_vec()).map_err(|_| AssetError::Invalid("not UTF-8".to_string()))
    }

    fn finalize(decoded: String, ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        ctx.get_mut::<Counts>()?.finalized.push(decoded.clone());
        Ok(Self(decoded.to_uppercase()))
    }

    fn placeholder(_: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self("?".to_string()))
    }

    fn release(self, ctx: &mut FinalizeCtx<'_>) -> Result<(), AssetError> {
        ctx.get_mut::<Counts>()?.released += 1;
        Ok(())
    }
}

/// Bytes as they are, with no placeholder, released by being dropped.
#[derive(Debug, PartialEq)]
struct Raw(Vec<u8>);

impl Asset for Raw {
    type Decoded = Vec<u8>;
    const EXTENSIONS: &'static [&'static str] = &["txt"];

    fn decode(bytes: &[u8], _: &DecodeCtx<'_>) -> Result<Vec<u8>, AssetError> {
        if bytes == b"panic" {
            panic!("a decoder with a bug");
        }
        Ok(bytes.to_vec())
    }

    fn finalize(decoded: Vec<u8>, _: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self(decoded))
    }
}

/// A fresh, empty asset root for one test, under `target/tmp`.
fn root(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("nadir-assets-server")
        .join(test);
    if dir.exists() {
        fs::remove_dir_all(&dir).expect("remove the previous run's directory");
    }
    fs::create_dir_all(dir.join("notes")).expect("create the test directory");
    fs::write(dir.join("notes/hello.txt"), "hello").expect("write a file");
    fs::write(dir.join("notes/other.txt"), "other").expect("write a file");
    fs::write(dir.join("notes/bad.txt"), [0xff, 0xfe]).expect("write a file");
    dir
}

/// Waits for every load and finishes them, with counters in the context.
fn finish(server: &mut AssetServer) -> Counts {
    let mut counts = Counts::default();
    server.finish_all_loads(&mut FinalizeCtx::new().with(&mut counts));
    counts
}

/// Finishes the loads the workers are done with, as a frame does.
fn finish_completed(server: &mut AssetServer) -> Counts {
    let mut counts = Counts::default();
    server.finish_completed_loads(&mut FinalizeCtx::new().with(&mut counts));
    counts
}

fn text(server: &AssetServer, handle: Handle<Text>) -> Option<&str> {
    server.get(handle).map(|text| text.0.as_str())
}

/// Files in memory that are read only once the test opens the gate, or
/// after 10 s, so that a failing test still ends.
struct Gated {
    files: HashMap<&'static str, &'static str>,
    gate: Arc<(Mutex<bool>, Condvar)>,
}

impl Gated {
    fn new(files: &[(&'static str, &'static str)]) -> (Self, Arc<(Mutex<bool>, Condvar)>) {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let source = Self {
            files: files.iter().copied().collect(),
            gate: Arc::clone(&gate),
        };
        (source, gate)
    }
}

fn open(gate: &(Mutex<bool>, Condvar)) {
    *gate.0.lock().expect("the gate") = true;
    gate.1.notify_all();
}

impl Source for Gated {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        let (open, opened) = &*self.gate;
        let guard = open.lock().expect("the gate");
        let _guard = opened
            .wait_timeout_while(guard, Duration::from_secs(10), |open| !*open)
            .expect("the gate");
        let file = self.files.get(path.as_str()).ok_or(AssetError::NotFound)?;
        Ok(file.as_bytes().to_vec())
    }
}

#[test]
fn loading_the_same_path_twice_gives_the_same_handle() {
    let mut server = AssetServer::new(root("same_path"), OnFailure::Placeholder);
    let hello = server.load::<Text>("notes/hello.txt");
    assert_eq!(
        server.load::<Text>("notes/hello.txt"),
        hello,
        "while loading"
    );
    let other = server.load::<Text>("notes/other.txt");
    assert_ne!(other, hello);
    // Paths are lowercased.
    assert_eq!(server.load::<Text>("Notes/HELLO.TXT"), hello);
    assert_eq!(finish(&mut server).finalized.len(), 2);
    assert_eq!(server.load::<Text>("notes/hello.txt"), hello, "once loaded");
    let missing = server.load::<Text>("notes/missing.txt");
    finish(&mut server);
    assert_eq!(
        server.load::<Text>("notes/missing.txt"),
        missing,
        "once failed"
    );
    assert_eq!(
        finish(&mut server),
        Counts::default(),
        "nothing is loaded again"
    );

    let assets = server.assets::<Text>().expect("texts were loaded");
    assert_eq!(assets.len(), 3);
    assert_eq!(assets.handle("notes/other.txt"), Some(other));
    assert_eq!(assets.handle("Notes/Other.TXT"), Some(other));
    assert_eq!(assets.handle("notes/unknown.txt"), None);
    assert_eq!(assets.path(hello), Some("notes/hello.txt"));
    assert_eq!(server.path(missing), Some("notes/missing.txt"));
}

#[test]
fn an_asset_is_made_once_its_load_is_finished() {
    let mut server = AssetServer::new(root("finish"), OnFailure::Placeholder);
    assert!(!server.has_pending());
    let hello = server.load::<Text>("notes/hello.txt");
    assert_eq!(server.state(hello), Some(LoadState::Loading));
    assert_eq!(text(&server, hello), None);
    assert!(server.has_pending());

    assert_eq!(finish(&mut server).finalized, ["hello"]);
    assert_eq!(server.state(hello), Some(LoadState::Loaded));
    assert_eq!(text(&server, hello), Some("HELLO"));
    assert_eq!(server.error(hello), None);
    assert!(!server.has_pending());
    assert_eq!(finish(&mut server), Counts::default());

    // A load after a finish waits for the next one.
    let other = server.load::<Text>("notes/other.txt");
    assert_eq!(server.state(other), Some(LoadState::Loading));
    assert_eq!(finish(&mut server).finalized, ["other"]);
    assert_eq!(text(&server, other), Some("OTHER"));
}

#[test]
fn loading_never_waits_for_the_file() {
    let (source, gate) = Gated::new(&[("notes/hello.txt", "hello")]);
    let mut server = AssetServer::with_source(source, OnFailure::Placeholder);
    // The source holds every read until the gate opens, so a load that read
    // the file would never return.
    let hello = server.load::<Text>("notes/hello.txt");
    let missing = server.load::<Text>("notes/missing.txt");
    // A frame's finish does not wait either.
    for _ in 0..3 {
        assert_eq!(finish_completed(&mut server), Counts::default());
    }
    assert_eq!(server.state(hello), Some(LoadState::Loading));
    assert_eq!(server.state(missing), Some(LoadState::Loading));
    assert!(server.has_pending());

    open(&gate);
    // Each frame finishes what the workers are done with.
    let mut finalized = Vec::new();
    for _ in 0..1000 {
        finalized.extend(finish_completed(&mut server).finalized);
        if !server.has_pending() {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(finalized, ["hello"]);
    assert_eq!(text(&server, hello), Some("HELLO"));
    assert_eq!(server.error(missing), Some(&AssetError::NotFound));
}

#[test]
fn assets_are_made_in_the_order_they_were_loaded() {
    let dir = root("order");
    let names: Vec<String> = (0..40).map(|i| format!("{i:02}")).collect();
    for name in &names {
        fs::write(dir.join(format!("notes/{name}.txt")), name).expect("write a file");
    }
    let mut server = AssetServer::new(dir, OnFailure::Placeholder);
    // Backwards, so that the order is the loads', not the names'.
    for name in names.iter().rev() {
        server.load::<Text>(&format!("notes/{name}.txt"));
    }
    let mut expected = names.clone();
    expected.reverse();
    assert_eq!(finish(&mut server).finalized, expected);
}

#[test]
fn each_finish_keeps_to_its_budget_but_makes_one_asset_at_least() {
    let mut server = AssetServer::new(root("budget"), OnFailure::Placeholder);
    let failed = |server: &AssetServer, handles: &[Handle<Text>]| {
        let failed = handles
            .iter()
            .filter(|&&handle| server.state(handle) == Some(LoadState::Failed));
        failed.count()
    };
    // Paths of the wrong type fail at once, with no worker, so all of them
    // are ready for the first call.
    let wrong: Vec<Handle<Text>> = (0..5).map(|i| server.load(&format!("{i}.qoi"))).collect();
    server.set_finish_budget(Duration::ZERO);
    for call in 1..=5 {
        finish_completed(&mut server);
        assert_eq!(failed(&server, &wrong), call, "a call of no budget");
    }
    let more: Vec<Handle<Text>> = (5..10).map(|i| server.load(&format!("{i}.qoi"))).collect();
    server.set_finish_budget(Duration::from_secs(60));
    finish_completed(&mut server);
    assert_eq!(failed(&server, &more), 5, "a call with time to spare");

    // Files the workers decode keep to it too.
    server.set_finish_budget(Duration::ZERO);
    let read: Vec<Handle<Text>> = ["notes/hello.txt", "notes/other.txt"]
        .into_iter()
        .map(|path| server.load(path))
        .collect();
    while server.has_pending() {
        let made = finish_completed(&mut server).finalized.len();
        assert!(made <= 1, "a call of no budget made {made} assets");
        thread::sleep(Duration::from_millis(1));
    }
    assert!(
        read.iter()
            .all(|&handle| server.state(handle) == Some(LoadState::Loaded))
    );
}

#[test]
fn the_types_take_turns_at_going_first() {
    let mut server = AssetServer::new(root("turns"), OnFailure::Placeholder);
    server.set_finish_budget(Duration::ZERO);
    // Paths of the wrong type fail with no worker, so all are ready at
    // once: a backlog of raw bytes, loaded first, and one text after it.
    let raws: Vec<Handle<Raw>> = (0..5).map(|i| server.load(&format!("{i}.qoi"))).collect();
    let text = server.load::<Text>("x.qoi");
    finish_completed(&mut server);
    finish_completed(&mut server);
    // A call of no budget makes one asset: the raw types' turn, then the
    // text's.
    assert_eq!(server.state(text), Some(LoadState::Failed));
    let made = |server: &AssetServer| {
        raws.iter()
            .filter(|&&handle| server.state(handle) == Some(LoadState::Failed))
            .count()
    };
    assert_eq!(made(&server), 1);
    // In a type, the order is the loads'.
    assert_eq!(server.state(raws[0]), Some(LoadState::Failed));
    for _ in 0..4 {
        finish_completed(&mut server);
    }
    assert_eq!(made(&server), 5);
}

#[test]
fn a_missing_file_shows_the_placeholder() {
    let mut server = AssetServer::new(root("missing"), OnFailure::Placeholder);
    let missing = server.load::<Text>("notes/missing-placeholder.txt");
    assert_eq!(server.state(missing), Some(LoadState::Loading));
    finish(&mut server);
    assert_eq!(server.state(missing), Some(LoadState::Failed));
    assert_eq!(server.error(missing), Some(&AssetError::NotFound));
    assert_eq!(text(&server, missing), Some("?"));
    // The failure is logged with the path.
    assert!(
        log::tail(log::RING_CAPACITY).iter().any(|line| {
            line.contains("notes/missing-placeholder.txt") && line.contains("no such file")
        }),
        "no log line names the file"
    );
}

#[test]
fn without_placeholders_a_failed_asset_is_nothing() {
    let mut server = AssetServer::new(root("nothing"), OnFailure::Nothing);
    let missing = server.load::<Text>("notes/missing.txt");
    finish(&mut server);
    assert_eq!(server.state(missing), Some(LoadState::Failed));
    assert_eq!(text(&server, missing), None);
}

#[test]
fn a_type_with_no_placeholder_has_nothing_to_show() {
    let mut server = AssetServer::new(root("no_placeholder"), OnFailure::Placeholder);
    let missing = server.load::<Raw>("notes/missing.txt");
    finish(&mut server);
    assert_eq!(server.error(missing), Some(&AssetError::NotFound));
    assert_eq!(server.get(missing), None);
}

#[test]
fn each_failure_says_why() {
    let mut server = AssetServer::new(root("failures"), OnFailure::Nothing);
    let cases = [
        (
            "notes/bad.txt",
            AssetError::Invalid("not UTF-8".to_string()),
        ),
        (
            "notes/hello.qoi",
            AssetError::Extension {
                expected: Text::EXTENSIONS,
            },
        ),
        (
            "notes/hello",
            AssetError::Extension {
                expected: Text::EXTENSIONS,
            },
        ),
        (
            "notes",
            AssetError::Extension {
                expected: Text::EXTENSIONS,
            },
        ),
        (
            "../hello.txt",
            AssetError::BadPath("it has a `.` or `..` part"),
        ),
        (
            "/notes/hello.txt",
            AssetError::BadPath("it is absolute, or has an empty part"),
        ),
        ("C:notes/hello.txt", AssetError::BadPath("it has a `:`")),
    ];
    let handles: Vec<_> = cases
        .iter()
        .map(|(path, _)| server.load::<Text>(path))
        .collect();
    finish(&mut server);
    for ((path, error), handle) in cases.iter().zip(handles) {
        assert_eq!(server.error(handle), Some(error), "{path}");
    }
    // A directory is no file.
    let dir = root("failures_dir");
    fs::create_dir(dir.join("dir.txt")).expect("make a directory");
    let mut server = AssetServer::new(dir, OnFailure::Nothing);
    let directory = server.load::<Text>("dir.txt");
    finish(&mut server);
    assert!(
        matches!(server.error(directory), Some(AssetError::Read(_))),
        "{:?}",
        server.error(directory)
    );
}

#[test]
fn a_decoder_that_panics_fails_only_its_asset() {
    let dir = root("panic");
    fs::write(dir.join("notes/panic.txt"), "panic").expect("write a file");
    let mut server = AssetServer::new(dir, OnFailure::Placeholder);
    let broken = server.load::<Raw>("notes/panic.txt");
    let hello = server.load::<Raw>("notes/hello.txt");
    // Frames, not `finish_all_loads`, so that a panic that went uncaught,
    // and so a result that never came, fails the test instead of hanging
    // it.
    for _ in 0..10_000 {
        finish_completed(&mut server);
        if !server.has_pending() {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(!server.has_pending(), "a load never finished");
    assert_eq!(
        server.error(broken),
        Some(&AssetError::Invalid(
            "reading or decoding it panicked".to_string()
        ))
    );
    assert_eq!(server.get(hello), Some(&Raw(b"hello".to_vec())));
    // The workers go on.
    let other = server.load::<Raw>("notes/other.txt");
    finish(&mut server);
    assert_eq!(server.get(other), Some(&Raw(b"other".to_vec())));
}

#[test]
fn a_resource_missing_from_the_context_fails_the_asset() {
    let mut server = AssetServer::new(root("no_context"), OnFailure::Placeholder);
    let hello = server.load::<Text>("notes/hello.txt");
    server.finish_all_loads(&mut FinalizeCtx::new());
    let Some(AssetError::MissingContext(resource)) = server.error(hello) else {
        panic!("{:?}", server.error(hello));
    };
    assert!(resource.ends_with("Counts"), "{resource}");
    // The placeholder needs no resource, so it shows.
    assert_eq!(text(&server, hello), Some("?"));
}

#[test]
fn types_keep_their_assets_apart() {
    let mut server = AssetServer::new(root("types"), OnFailure::Placeholder);
    let text_handle = server.load::<Text>("notes/hello.txt");
    let raw = server.load::<Raw>("notes/hello.txt");
    assert!(server.assets::<Raw>().is_some());
    finish(&mut server);
    assert_eq!(text(&server, text_handle), Some("HELLO"));
    assert_eq!(server.get(raw), Some(&Raw(b"hello".to_vec())));
    assert_eq!(server.assets::<Text>().map(|assets| assets.len()), Some(1));

    // A server that holds nothing under a handle gives nothing for it.
    let other = AssetServer::new(root("types_other"), OnFailure::Placeholder);
    assert_eq!(other.state(text_handle), None);
    assert_eq!(other.get(text_handle), None);
}

#[test]
fn unloading_a_scope_frees_the_assets_no_other_scope_holds() {
    let mut server = AssetServer::new(root("scopes"), OnFailure::Placeholder);
    let level = server.load_in::<Text>("notes/hello.txt", Scope::Level);
    let both = server.load_in::<Text>("notes/other.txt", Scope::Level);
    assert_eq!(
        server.load::<Text>("notes/other.txt"),
        both,
        "the same asset"
    );
    let missing = server.load_in::<Text>("notes/missing.txt", Scope::Level);
    let raw = server.load_in::<Raw>("notes/hello.txt", Scope::Transient);
    assert_eq!(finish(&mut server).finalized.len(), 2);

    // The level's own asset, and its failed one with its placeholder, go.
    assert_eq!(server.unload_scope(Scope::Level), 2);
    for gone in [level, missing] {
        assert_eq!(server.state(gone), None);
        assert_eq!(server.get(gone), None);
        assert_eq!(server.path(gone), None);
    }
    let texts = server.assets::<Text>().expect("texts were loaded");
    assert_eq!(texts.handle("notes/hello.txt"), None);
    assert_eq!(texts.len(), 1);
    // The global scope still holds the other, and the transient one is
    // another type's.
    assert_eq!(text(&server, both), Some("OTHER"));
    assert_eq!(server.get(raw), Some(&Raw(b"hello".to_vec())));
    // They are freed by the next finish: the loaded text and the
    // placeholder.
    assert!(server.has_pending());
    assert_eq!(finish(&mut server).released, 2);
    assert!(!server.has_pending());
    assert_eq!(
        server.unload_scope(Scope::Level),
        0,
        "nothing is left in it"
    );

    // Loading the path again loads it anew, under another handle.
    let again = server.load_in::<Text>("notes/hello.txt", Scope::Level);
    assert_ne!(again, level);
    assert_eq!(server.state(level), None, "the old handle stays stale");
    assert_eq!(finish(&mut server).finalized, ["hello"]);
    assert_eq!(text(&server, again), Some("HELLO"));

    assert_eq!(server.unload_scope(Scope::Global), 1);
    assert_eq!(server.state(both), None);
    assert_eq!(server.unload_scope(Scope::Transient), 1);
    assert_eq!(server.get(raw), None);
    assert_eq!(
        finish(&mut server).released,
        1,
        "only the text releases itself"
    );
    assert_eq!(server.assets::<Text>().map(|assets| assets.len()), Some(1));
}

/// Each group's number is a scope of its own, the first and the last ones
/// too, apart from the level's and from each other's.
#[test]
fn each_group_is_a_scope_of_its_own() {
    let mut server = AssetServer::new(root("group_scopes"), OnFailure::Nothing);
    let arena = server.load_in::<Text>("notes/hello.txt", Scope::Group(1));
    let shared = server.load_in::<Text>("notes/other.txt", Scope::Group(1));
    for scope in [Scope::Group(0), Scope::Group(u16::MAX), Scope::Level] {
        assert_eq!(
            server.load_in::<Text>("notes/other.txt", scope),
            shared,
            "{scope:?}"
        );
    }
    finish(&mut server);
    assert_eq!(server.unload_scope(Scope::Group(2)), 0, "none is in it");

    // The arena's own asset goes, and the one that others hold stays until
    // the last of them goes.
    assert_eq!(server.unload_scope(Scope::Group(1)), 1);
    assert_eq!(server.state(arena), None);
    for scope in [Scope::Group(0), Scope::Level] {
        assert_eq!(server.unload_scope(scope), 0, "{scope:?}");
        assert_eq!(text(&server, shared), Some("OTHER"), "{scope:?}");
    }
    assert_eq!(server.unload_scope(Scope::Group(u16::MAX)), 1);
    assert_eq!(server.state(shared), None);
    assert_eq!(finish(&mut server).released, 2);
}

/// An asset is in a scope once, however often it was loaded in it.
#[test]
fn one_unload_takes_a_scope_that_an_asset_was_loaded_in_twice() {
    for scope in [Scope::Level, Scope::Group(7)] {
        let mut server = AssetServer::new(root("loaded_twice"), OnFailure::Nothing);
        let twice = server.load_in::<Text>("notes/hello.txt", scope);
        assert_eq!(server.load_in::<Text>("notes/hello.txt", scope), twice);
        assert_eq!(server.unload_scope(scope), 1, "{scope:?}");
        assert_eq!(server.state(twice), None, "{scope:?}");
    }
}

#[test]
fn an_asset_unloaded_while_it_loads_is_never_made() {
    let (source, gate) = Gated::new(&[("notes/hello.txt", "hello")]);
    let mut server = AssetServer::with_source(source, OnFailure::Placeholder);
    let hello = server.load_in::<Text>("notes/hello.txt", Scope::Transient);
    assert_eq!(server.unload_scope(Scope::Transient), 1);
    assert_eq!(server.state(hello), None);
    // The worker still owes its result, so the server is not done.
    assert!(server.has_pending());
    open(&gate);
    assert_eq!(finish(&mut server), Counts::default());
    assert!(!server.has_pending());
    assert_eq!(server.assets::<Text>().map(|assets| assets.len()), Some(0));
}

#[test]
fn a_release_that_fails_is_logged_with_the_path() {
    let mut server = AssetServer::new(root("release_fails"), OnFailure::Placeholder);
    let hello = server.load_in::<Text>("notes/hello.txt", Scope::Level);
    finish(&mut server);
    assert_eq!(server.unload_scope(Scope::Level), 1);
    assert_eq!(server.state(hello), None);
    server.finish_completed_loads(&mut FinalizeCtx::new());
    assert!(!server.has_pending(), "it is dropped all the same");
    assert!(
        log::tail(log::RING_CAPACITY).iter().any(|line| {
            line.contains("asset `notes/hello.txt`: it could not be freed")
                && line.contains("Counts")
        }),
        "no log line names the file"
    );
}

#[test]
fn load_now_makes_the_asset_before_it_returns() {
    let mut server = AssetServer::new(root("load_now"), OnFailure::Placeholder);
    let mut counts = Counts::default();
    let hello = server
        .load_now::<Text>("Notes/Hello.txt", &mut FinalizeCtx::new().with(&mut counts))
        .expect("loaded");
    assert_eq!(text(&server, hello), Some("HELLO"));
    assert_eq!(server.state(hello), Some(LoadState::Loaded));
    assert_eq!(counts.finalized, ["hello"]);
    assert!(!server.has_pending(), "nothing is left for a finish");
    // The same path gives the same handle, now or later, and is not made
    // again.
    let mut counts = Counts::default();
    let again =
        server.load_now::<Text>("notes/hello.txt", &mut FinalizeCtx::new().with(&mut counts));
    assert_eq!(again, Ok(hello));
    assert_eq!(server.load::<Text>("notes/hello.txt"), hello);
    assert_eq!(counts, Counts::default());
    // It is in the scope it was loaded in now too.
    let in_level =
        server.load_now_in::<Text>("notes/hello.txt", Scope::Level, &mut FinalizeCtx::new());
    assert_eq!(in_level, Ok(hello));
    assert_eq!(server.unload_scope(Scope::Global), 0);
    assert_eq!(text(&server, hello), Some("HELLO"));
}

#[test]
fn load_now_returns_why_it_failed_and_the_asset_shows_its_placeholder() {
    let mut server = AssetServer::new(root("load_now_fails"), OnFailure::Placeholder);
    let mut counts = Counts::default();
    let mut ctx = FinalizeCtx::new().with(&mut counts);
    assert_eq!(
        server.load_now::<Text>("notes/missing.txt", &mut ctx),
        Err(AssetError::NotFound)
    );
    assert_eq!(
        server.load_now::<Text>("notes/bad.txt", &mut ctx),
        Err(AssetError::Invalid("not UTF-8".to_string()))
    );
    assert_eq!(
        server.load_now::<Text>("notes/hello.png", &mut ctx),
        Err(AssetError::Extension {
            expected: &["txt", "text"]
        })
    );
    // Under its handle, as for any load: failed, with its placeholder.
    let missing = server.load::<Text>("notes/missing.txt");
    assert_eq!(server.state(missing), Some(LoadState::Failed));
    assert_eq!(text(&server, missing), Some("?"));
    // Asked again, it fails again, from what it holds.
    assert_eq!(
        server.load_now::<Text>("notes/missing.txt", &mut ctx),
        Err(AssetError::NotFound)
    );
    // A resource the context lacks fails it too, as it would a finish, and
    // for good: a later finish with the resource does not make it.
    let mut bare = AssetServer::new(root("load_now_bare"), OnFailure::Nothing);
    assert_eq!(
        bare.load_now::<Text>("notes/hello.txt", &mut FinalizeCtx::new()),
        Err(AssetError::MissingContext(std::any::type_name::<Counts>()))
    );
    assert_eq!(finish(&mut bare), Counts::default());
    let hello = bare.load::<Text>("notes/hello.txt");
    assert_eq!(bare.state(hello), Some(LoadState::Failed));
    // A decoder that panics fails its asset, on this thread as on a worker.
    let dir = root("load_now_panic");
    fs::write(dir.join("notes/panic.txt"), "panic").expect("write a file");
    let mut server = AssetServer::new(dir, OnFailure::Nothing);
    assert_eq!(
        server.load_now::<Raw>("notes/panic.txt", &mut FinalizeCtx::new()),
        Err(AssetError::Invalid(
            "reading or decoding it panicked".to_string()
        ))
    );
}

#[test]
fn load_now_waits_for_a_load_already_on_a_worker_and_leaves_the_others() {
    let (source, gate) = Gated::new(&[("notes/hello.txt", "hello"), ("notes/other.txt", "other")]);
    let mut server = AssetServer::with_source(source, OnFailure::Placeholder);
    let other = server.load::<Text>("notes/other.txt");
    let hello = server.load::<Text>("notes/hello.txt");
    // The workers wait at the gate until another thread opens it.
    let opener = thread::spawn({
        let gate = Arc::clone(&gate);
        move || {
            thread::sleep(Duration::from_millis(20));
            open(&gate);
        }
    });
    let mut counts = Counts::default();
    let now = server.load_now::<Text>("notes/hello.txt", &mut FinalizeCtx::new().with(&mut counts));
    opener.join().expect("the opener");
    assert_eq!(now, Ok(hello));
    assert_eq!(text(&server, hello), Some("HELLO"));
    assert_eq!(counts.finalized, ["hello"]);
    // The other load is left for a finish, decoded or not.
    assert_eq!(server.state(other), Some(LoadState::Loading));
    assert_eq!(finish(&mut server).finalized, ["other"]);
    assert_eq!(text(&server, other), Some("OTHER"));
}

#[test]
fn load_now_makes_its_asset_alone_of_those_the_workers_decoded() {
    let mut server = AssetServer::new(root("load_now_decoded"), OnFailure::Placeholder);
    let hello = server.load::<Text>("notes/hello.txt");
    let other = server.load::<Text>("notes/other.txt");
    // Time for the workers to decode both, so that waiting for one takes
    // the other's result too; the test holds either way.
    thread::sleep(Duration::from_millis(20));
    let mut counts = Counts::default();
    assert_eq!(
        server.load_now::<Text>("notes/other.txt", &mut FinalizeCtx::new().with(&mut counts)),
        Ok(other)
    );
    assert_eq!(counts.finalized, ["other"]);
    assert_eq!(server.state(hello), Some(LoadState::Loading));
    // The first is made by the next finish, and the second not again.
    assert_eq!(finish(&mut server).finalized, ["hello"]);
    assert_eq!(text(&server, hello), Some("HELLO"));
}

/// Decoded values of [`Held`] alive now, and the most alive at once:
/// [`Held`] is used by one test alone, since tests run at once.
static ALIVE: AtomicUsize = AtomicUsize::new(0);
static MOST_ALIVE: AtomicUsize = AtomicUsize::new(0);

/// A decoded value that counts itself in [`ALIVE`] while it lives.
struct Alive;

impl Alive {
    fn new() -> Self {
        let alive = ALIVE.fetch_add(1, Ordering::SeqCst) + 1;
        MOST_ALIVE.fetch_max(alive, Ordering::SeqCst);
        Self
    }
}

impl Drop for Alive {
    fn drop(&mut self) {
        ALIVE.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An asset whose decoded values count themselves: made, the value is
/// dropped.
#[derive(Debug)]
struct Held;

impl Asset for Held {
    type Decoded = Alive;
    const EXTENSIONS: &'static [&'static str] = &["held"];

    fn decode(_: &[u8], _: &DecodeCtx<'_>) -> Result<Alive, AssetError> {
        Ok(Alive::new())
    }

    fn finalize(_: Alive, _: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self)
    }
}

/// A second type of plain data, beside [`Raw`].
#[derive(Debug)]
struct Plain;

impl Asset for Plain {
    type Decoded = ();
    const EXTENSIONS: &'static [&'static str] = &["bin"];

    fn decode(_: &[u8], _: &DecodeCtx<'_>) -> Result<(), AssetError> {
        Ok(())
    }

    fn finalize((): (), _: &mut FinalizeCtx<'_>) -> Result<Self, AssetError> {
        Ok(Self)
    }
}

/// Any path, read as one byte, counting the reads.
#[derive(Default)]
struct Counted(Arc<AtomicUsize>);

impl Source for Counted {
    fn read(&self, _: &AssetPath) -> Result<Vec<u8>, AssetError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(vec![0])
    }
}

/// Waits up to 10 s for `done`, checking every millisecond.
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        thread::sleep(Duration::from_millis(1));
    }
}

/// Long enough for a worker that is free to read a file it may.
const SETTLE: Duration = Duration::from_millis(100);

#[test]
fn a_stalled_main_thread_holds_at_most_read_ahead_decoded_assets() {
    let reads = Arc::new(AtomicUsize::new(0));
    let mut server = AssetServer::with_source(Counted(Arc::clone(&reads)), OnFailure::Nothing);
    server.set_read_ahead(3);
    let handles: Vec<Handle<Held>> = (0..10)
        .map(|index| server.load(&format!("{index}.held")))
        .collect();
    let alive = || ALIVE.load(Ordering::SeqCst);
    wait_until("three files decoded", || alive() == 3);
    // The main thread makes nothing: the workers stop at three.
    thread::sleep(SETTLE);
    assert_eq!(MOST_ALIVE.load(Ordering::SeqCst), 3);

    // A finish of no budget makes one, and one more is read.
    server.set_finish_budget(Duration::ZERO);
    server.finish_completed_loads(&mut FinalizeCtx::new());
    let loaded = |server: &AssetServer| {
        let loaded = handles
            .iter()
            .filter(|&&handle| server.state(handle) == Some(LoadState::Loaded));
        loaded.count()
    };
    assert_eq!(loaded(&server), 1);
    wait_until("a fourth file decoded", || alive() == 3);
    thread::sleep(SETTLE);
    assert_eq!(MOST_ALIVE.load(Ordering::SeqCst), 3);

    // Waiting for every load reads past the limit, and makes them all.
    server.finish_all_loads(&mut FinalizeCtx::new());
    assert_eq!(loaded(&server), 10);
    assert_eq!(alive(), 0);

    // Reloads hold places too.
    MOST_ALIVE.store(0, Ordering::SeqCst);
    assert_eq!(server.reload_all(), 10);
    wait_until("three reloads decoded", || alive() == 3);
    thread::sleep(SETTLE);
    assert_eq!(MOST_ALIVE.load(Ordering::SeqCst), 3);
    // A reload made gives its place back, and one more is read: the
    // reads count places taken, whenever the main thread looks.
    assert_eq!(reads.load(Ordering::SeqCst), 13);
    server.finish_completed_loads(&mut FinalizeCtx::new());
    wait_until("a fourth reload read", || {
        reads.load(Ordering::SeqCst) == 14
    });
    wait_until("a fourth reload decoded", || alive() == 3);
    thread::sleep(SETTLE);
    assert_eq!(reads.load(Ordering::SeqCst), 14);
    assert_eq!(MOST_ALIVE.load(Ordering::SeqCst), 3);
    server.finish_all_loads(&mut FinalizeCtx::new());
    assert_eq!(alive(), 0);
}

#[test]
fn read_ahead_is_twice_the_workers_unless_set_and_one_at_least() {
    let mut server = AssetServer::new(root("read_ahead"), OnFailure::Nothing);
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    assert_eq!(server.read_ahead(), 2 * cores.saturating_sub(2).clamp(1, 4));
    server.set_read_ahead(16);
    assert_eq!(server.read_ahead(), 16);
    server.set_read_ahead(0);
    assert_eq!(server.read_ahead(), 1);
}

/// Runs `test` on a thread of its own, and fails if it has not ended in
/// 30 s: a wait that never ends fails the test instead of hanging it.
fn ends(test: impl FnOnce() + Send + 'static) {
    let (ended, end) = mpsc::channel();
    let runner = thread::spawn(move || {
        test();
        ended.send(()).expect("the test waits");
    });
    match end.recv_timeout(Duration::from_secs(30)) {
        Ok(()) => runner.join().expect("the test passes"),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            // The test panicked: report its own failure.
            if let Err(panic) = runner.join() {
                std::panic::resume_unwind(panic);
            }
        }
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("it waited for good"),
    }
}

#[test]
fn a_load_waited_for_is_read_past_read_ahead() {
    ends(|| {
        let reads = Arc::new(AtomicUsize::new(0));
        let mut server = AssetServer::with_source(Counted(Arc::clone(&reads)), OnFailure::Nothing);
        server.set_read_ahead(1);
        let _first = server.load::<Raw>("1.txt");
        let _second = server.load::<Raw>("2.txt");
        let third = server.load::<Raw>("3.txt");
        wait_until("the first file read", || reads.load(Ordering::SeqCst) == 1);
        thread::sleep(SETTLE);
        assert_eq!(reads.load(Ordering::SeqCst), 1, "read past the limit");
        // The third waits behind the second, which waits for the first's
        // place: `load_now` waits for it, so the workers read on.
        let now = server.load_now::<Raw>("3.txt", &mut FinalizeCtx::new());
        assert_eq!(now, Ok(third));
        assert_eq!(server.get(third), Some(&Raw(vec![0])));
    });
}

#[test]
fn waiting_for_every_load_reads_past_read_ahead_in_every_type() {
    ends(|| {
        let mut server = AssetServer::with_source(Counted::default(), OnFailure::Nothing);
        server.set_read_ahead(1);
        // The first type's loads come first, and hold the only place
        // while the server waits for the second's.
        let raw: Vec<Handle<Raw>> = (0..4)
            .map(|index| server.load(&format!("{index}.txt")))
            .collect();
        let plain: Vec<Handle<Plain>> = (0..4)
            .map(|index| server.load(&format!("{index}.bin")))
            .collect();
        server.finish_all_loads(&mut FinalizeCtx::new());
        assert!(
            raw.iter()
                .all(|&handle| server.state(handle) == Some(LoadState::Loaded))
        );
        assert!(
            plain
                .iter()
                .all(|&handle| server.state(handle) == Some(LoadState::Loaded))
        );
    });
}

#[test]
fn a_server_whose_workers_wait_for_a_place_drops() {
    ends(|| {
        let reads = Arc::new(AtomicUsize::new(0));
        let mut server = AssetServer::with_source(Counted(Arc::clone(&reads)), OnFailure::Nothing);
        server.set_read_ahead(1);
        for index in 0..8 {
            server.load::<Raw>(&format!("{index}.txt"));
        }
        wait_until("a file read", || reads.load(Ordering::SeqCst) == 1);
        thread::sleep(SETTLE);
        drop(server);
        assert_eq!(
            reads.load(Ordering::SeqCst),
            1,
            "a stopped job read its file"
        );
    });
}

#[test]
fn an_unloaded_asset_gives_its_place_back_at_the_next_finish() {
    let reads = Arc::new(AtomicUsize::new(0));
    let mut server = AssetServer::with_source(Counted(Arc::clone(&reads)), OnFailure::Nothing);
    server.set_read_ahead(1);
    let gone = server.load_in::<Raw>("gone.txt", Scope::Level);
    let kept = server.load::<Raw>("kept.txt");
    wait_until("the first file read", || reads.load(Ordering::SeqCst) == 1);
    thread::sleep(SETTLE);
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    server.unload_scope(Scope::Level);
    assert_eq!(server.state(gone), None);
    // The finish drops what was read for the unloaded asset, so the next
    // file is read.
    server.finish_completed_loads(&mut FinalizeCtx::new());
    wait_until("the second file read", || reads.load(Ordering::SeqCst) == 2);
    server.finish_all_loads(&mut FinalizeCtx::new());
    assert_eq!(server.get(kept), Some(&Raw(vec![0])));
}
