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

//! The disk's thread: what it makes, in which order, and that its end
//! loses nothing. [`BusyDisk`] keeps one busy for the tests of what is
//! written on it.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use nadir_core::log;

use super::*;

/// How long a test's write holds the disk if nothing lets it go, so that a
/// caller that waits for it fails its test, and does not hang.
const LONGEST: Duration = Duration::from_secs(30);

/// A [`DiskThread`] that is busy with a write of the test's, as a slow disk
/// keeps it, until [`BusyDisk::free`]: what it is given meanwhile waits.
pub(crate) struct BusyDisk {
    /// Dropped first, which lets the write end, so that a test that fails
    /// does not wait for it.
    hold: Sender<()>,
    thread: DiskThread,
}

impl BusyDisk {
    pub(crate) fn start() -> Self {
        Self::start_in(None)
    }

    /// The disk of a run of a game whose runs share the lock `lock`.
    pub(crate) fn start_in(lock: Option<&Path>) -> Self {
        let thread = DiskThread::start(lock.map(Path::to_path_buf));
        let (hold, held) = mpsc::channel::<()>();
        let (begun, begins) = mpsc::channel();
        let _ = thread.disk().write(Path::new("busy"), move || {
            begun.send(()).expect("the test waits for it");
            // Ends once the test drops `hold`, too.
            let _ = held.recv_timeout(LONGEST);
            Ok(())
        });
        begins.recv().expect("the write begins");
        Self { hold, thread }
    }

    pub(crate) fn disk(&self) -> Disk {
        self.thread.disk()
    }

    /// How many writes wait for it.
    pub(crate) fn waiting(&self) -> usize {
        self.thread.queue.lock().waiting.len()
    }

    /// Lets the disk go on with what waits. Dropping the thread waits until
    /// that is written.
    pub(crate) fn free(self) -> DiskThread {
        let Self { hold, thread } = self;
        drop(hold);
        thread
    }
}

/// Whether `done` comes true within [`LONGEST`].
fn until(done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > LONGEST {
            return false;
        }
        thread::sleep(Duration::from_millis(1));
    }
    true
}

/// Whether a record of the log holds `text`.
pub(crate) fn logged(text: &str) -> bool {
    let records = log::tail(log::RING_CAPACITY);
    records.iter().any(|record| record.contains(text))
}

/// Waits until the run whose lock is `lock` waits for another run of its game
/// to have written its files.
pub(crate) fn waits_its_turn(lock: &Path) {
    let said = format!("{} is locked", lock.display());
    assert!(until(|| logged(&said)), "it waits for the other run");
}

/// Waits until `disk` is making the last write it was given, which something
/// holds up.
pub(crate) fn begun(disk: &Disk) {
    let queue = disk.0.as_ref().expect("a thread");
    let making_the_last = || {
        let line = queue.lock();
        line.writing && line.waiting.is_empty()
    };
    assert!(until(making_the_last), "the write begins");
}

/// Waits until `disk` has made every write it was given before.
pub(crate) fn caught_up(disk: &Disk) {
    let (made, done) = mpsc::channel();
    let _ = disk.write(Path::new("caught up"), move || {
        made.send(()).expect("the test waits for it");
        Ok(())
    });
    done.recv_timeout(LONGEST).expect("the write is made");
}

/// The writes made, by name, in their order.
struct Made {
    say: Sender<&'static str>,
    said: Receiver<&'static str>,
}

impl Made {
    fn new() -> Self {
        let (say, said) = mpsc::channel();
        Self { say, said }
    }

    /// A write that says `name` as it is made, and goes well.
    fn write(&self, name: &'static str) -> impl FnOnce() -> Outcome + Send + 'static {
        let say = self.say.clone();
        move || {
            say.send(name).expect("the test keeps the other end");
            Ok(())
        }
    }

    fn so_far(&self) -> Vec<&'static str> {
        self.said.try_iter().collect()
    }
}

/// The name of the thread this runs on, sent to the test.
fn say_where(say: Sender<Option<String>>) -> impl FnOnce() -> Outcome + Send + 'static {
    move || {
        let name = thread::current().name().map(str::to_string);
        say.send(name).expect("the test keeps the other end");
        Err("it is full".to_string())
    }
}

#[test]
fn with_no_thread_a_write_is_made_before_it_returns_by_its_caller() {
    let (say, said) = mpsc::channel();
    let disk = Disk::default();
    let write = disk.write(Path::new("a"), say_where(say));
    assert_eq!(write.outcome(), Some(&Err("it is full".to_string())));
    let caller = thread::current().name().map(str::to_string);
    assert_eq!(said.try_recv(), Ok(caller));
    assert_eq!(format!("{disk:?}"), "Disk { thread: false }");
}

#[test]
fn a_write_is_made_by_the_thread_while_its_caller_goes_on() {
    let busy = BusyDisk::start();
    assert_eq!(format!("{:?}", busy.disk()), "Disk { thread: true }");
    let (say, said) = mpsc::channel();
    let write = busy.disk().write(Path::new("a"), say_where(say));
    // It has returned, with the disk still busy.
    assert_eq!(write.outcome(), None);
    assert!(said.try_recv().is_err(), "it has not begun");
    let thread = busy.free();
    caught_up(&thread.disk());
    assert_eq!(write.outcome(), Some(&Err("it is full".to_string())));
    assert_eq!(said.try_recv(), Ok(Some("nadir-disk".to_string())));
}

#[test]
fn a_later_write_of_a_file_takes_the_place_of_one_that_has_not_begun() {
    let busy = BusyDisk::start();
    let made = Made::new();
    let (a, b) = (Path::new("a"), Path::new("b"));
    let first = busy.disk().write(a, made.write("a, first"));
    let other = busy.disk().write(b, made.write("b"));
    let second = busy.disk().write(a, made.write("a, second"));
    let last = busy.disk().write(a, made.write("a, last"));
    drop(busy.free());
    // In the first's place in the line, before the other file.
    assert_eq!(made.so_far(), ["a, last", "b"]);
    assert_eq!((first.outcome(), second.outcome()), (None, None));
    assert_eq!(
        (last.outcome(), other.outcome()),
        (Some(&Ok(())), Some(&Ok(())))
    );
}

#[test]
fn a_write_that_has_begun_is_made_before_a_later_one_of_its_file() {
    // The write that keeps the disk busy is of the file `busy`.
    let busy = BusyDisk::start();
    let made = Made::new();
    let later = busy
        .disk()
        .write(Path::new("busy"), made.write("the later one"));
    assert_eq!(busy.waiting(), 1, "it waits for the first to end");
    assert_eq!(later.outcome(), None);
    drop(busy.free());
    assert_eq!(made.so_far(), ["the later one"]);
    assert_eq!(later.outcome(), Some(&Ok(())));
}

#[test]
fn the_end_of_the_thread_waits_for_every_write_and_says_how_many() {
    let busy = BusyDisk::start();
    let made = Made::new();
    let names = ["a", "b", "c", "d", "e", "f"];
    for name in names {
        let write = made.write(name);
        let _ = busy.disk().write(Path::new(name), move || {
            // Long enough for an end that does not wait to come first.
            thread::sleep(Duration::from_millis(10));
            write()
        });
    }
    // The write that keeps it busy ends only once the end has begun, with 7
    // left.
    let BusyDisk { hold, thread } = busy;
    let queue = Arc::clone(&thread.queue);
    let free = thread::spawn(move || {
        let ending = until(|| queue.lock().closed);
        drop(hold);
        ending
    });
    drop(thread);
    assert_eq!(made.so_far(), names);
    assert!(
        free.join().expect("it lets the disk go"),
        "it takes no more"
    );
    assert!(logged("files still to be written before the game ends: 7"));
}

#[test]
fn a_write_that_panics_has_failed_and_the_next_one_is_made() {
    let thread = DiskThread::start(None);
    let made = Made::new();
    let broken = thread
        .disk()
        .write(Path::new("broken"), || panic!("a bug in a write"));
    let next = thread.disk().write(Path::new("next"), made.write("next"));
    drop(thread);
    assert_eq!(
        broken.outcome(),
        Some(&Err("writing broken panicked".to_string()))
    );
    assert_eq!(next.outcome(), Some(&Ok(())));
    assert_eq!(made.so_far(), ["next"]);
}

#[test]
fn once_the_thread_has_ended_a_write_is_made_before_it_returns() {
    let thread = DiskThread::start(None);
    let disk = thread.disk();
    drop(thread);
    let (say, said) = mpsc::channel();
    let write = disk.write(Path::new("a"), say_where(say));
    assert_eq!(write.outcome(), Some(&Err("it is full".to_string())));
    let caller = thread::current().name().map(str::to_string);
    assert_eq!(said.try_recv(), Ok(caller));
}

#[test]
fn where_the_system_refuses_the_thread_each_write_is_made_before_it_returns() {
    let refused = DiskThread::start_with(None, |_, _| Err(io::Error::other("no more threads")));
    let made = Made::new();
    let write = refused.disk().write(Path::new("a"), made.write("a"));
    assert_eq!(write.outcome(), Some(&Ok(())));
    assert_eq!(made.so_far(), ["a"]);
    assert!(logged(
        "no thread to write the saves and the settings, so the game waits for the disk as it \
         writes them: no more threads"
    ));
}

#[test]
fn a_thread_that_has_made_its_writes_has_none_left_as_it_ends() {
    let thread = DiskThread::start(None);
    let _ = thread.disk().write(Path::new("a"), || Ok(()));
    caught_up(&thread.disk());
    assert!(until(|| !thread.queue.lock().writing), "it rests");
    assert_eq!(thread.queue.close(), 0);
}

/// A folder for one test, with the path of a lock in it.
fn folder_and_lock(test: &str) -> (PathBuf, PathBuf) {
    let folder = std::env::temp_dir().join(format!("nadir-disk-{test}-{}", std::process::id()));
    // Left by an earlier run of the test, if any.
    let _ = fs::remove_dir_all(&folder);
    // The thread makes the folder.
    let lock = folder.join("data").join(LOCK_FILE);
    (folder, lock)
}

#[test]
fn a_run_writes_its_files_after_those_that_another_run_still_has_to_write() {
    // The player closes the game while it still writes, and starts it again.
    let (folder, lock) = folder_and_lock("two_runs");
    let made = Made::new();
    let last = BusyDisk::start_in(Some(&lock));
    let _ = last.disk().write(Path::new("a"), made.write("the older a"));
    let new = DiskThread::start(Some(lock.clone()));
    let newer = new.disk().write(Path::new("a"), made.write("the newer a"));
    waits_its_turn(&lock);
    // Its own later write takes the place of the one that waits for its turn.
    let newest = new.disk().write(Path::new("a"), made.write("the newest a"));
    assert_eq!(made.so_far(), Vec::<&str>::new());
    drop(last.free());
    drop(new);
    assert_eq!(made.so_far(), ["the older a", "the newest a"]);
    assert_eq!((newer.outcome(), newest.outcome()), (None, Some(&Ok(()))));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_run_with_nothing_to_write_leaves_the_turn_to_the_others() {
    let (folder, lock) = folder_and_lock("idle_run");
    let thread = DiskThread::start(Some(lock.clone()));
    for _ in 0..2 {
        caught_up(&thread.disk());
        // Its game goes on, and another run could write.
        let file = File::options().write(true).open(&lock).expect("the lock");
        assert!(until(|| file.try_lock().is_ok()), "the lock is free");
    }
    drop(thread);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_lock_that_cannot_be_had_is_warned_of_once_and_the_writes_are_made() {
    let (folder, lock) = folder_and_lock("no_lock");
    fs::create_dir_all(&folder).expect("the folder is made");
    // A file where the lock's folder goes.
    fs::write(folder.join("data"), b"no folder").expect("written");
    let thread = DiskThread::start(Some(lock.clone()));
    let made = Made::new();
    for name in ["a", "b"] {
        let _ = thread.disk().write(Path::new(name), made.write(name));
        caught_up(&thread.disk());
    }
    drop(thread);
    assert_eq!(made.so_far(), ["a", "b"]);
    let warned = format!("{} cannot be locked", lock.display());
    let records = log::tail(log::RING_CAPACITY);
    let times = records.iter().filter(|it| it.contains(&warned)).count();
    assert_eq!(times, 1);
    let _ = fs::remove_dir_all(&folder);
}
