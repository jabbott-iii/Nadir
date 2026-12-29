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

//! Files written while the game goes on (ADR-0141): the saves and the
//! settings file, which a thread writes while [`App::run`](crate::App::run)
//! runs, so that a busy disk holds up no frame.
//!
//! `App::run` keeps the [`DiskThread`], and [`Saves`](crate::Saves) and the
//! settings file each hold a [`Disk`], by which they hand it their writes.
//! With no thread, as in a test or a recording, a [`Disk`] makes a write
//! before it returns, so that every run goes the same.
//!
//! `App::run` closes the window before it waits for the last writes, so a
//! player can start the game again while they are made. The runs of a game
//! take turns to write ([`Turn`]), so that no older save takes the place of a
//! newer one.

use std::collections::VecDeque;
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io;
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};

use nadir_core::log::{error, info, warn};

/// The file, in a game's data folder, whose lock the game's runs take turns by
/// ([`Turn`]). It stays empty.
pub(crate) const LOCK_FILE: &str = "saves.lock";

/// How a write went, or why it failed.
pub(crate) type Outcome = Result<(), String>;

/// Where writes are handed over: to a [`DiskThread`], or, by default, to
/// none, so that each is made on the thread that hands it over.
#[derive(Clone, Default)]
pub(crate) struct Disk(Option<Arc<Queue>>);

impl Disk {
    /// Has the file `path` written by `write`: by the [`DiskThread`], at the
    /// end of its line of writes, while the caller goes on; or, with none,
    /// before this returns.
    ///
    /// A write of the same file that has not begun is dropped, and this one
    /// takes its place in the line. So at most one waits for each file, however
    /// long the disk takes.
    ///
    /// `write` logs how it went: by the time it ends, the game may have.
    pub(crate) fn write(
        &self,
        path: &Path,
        write: impl FnOnce() -> Outcome + Send + 'static,
    ) -> Write {
        let handed = Write(Arc::default());
        let job = Job {
            path: path.to_path_buf(),
            write: Box::new(write),
            outcome: Arc::clone(&handed.0),
        };
        let left = match &self.0 {
            Some(queue) => queue.push(job).err(),
            None => Some(job),
        };
        if let Some(job) = left {
            let outcome = (job.write)();
            // Nothing else sets it: the job is only here.
            let _ = job.outcome.set(outcome);
        }
        handed
    }
}

impl fmt::Debug for Disk {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Disk")
            .field("thread", &self.0.is_some())
            .finish()
    }
}

/// A write that was handed to a [`Disk`].
#[derive(Debug)]
pub(crate) struct Write(Arc<OnceLock<Outcome>>);

impl Write {
    /// How it went, once it has ended. Never, if a later write of the same
    /// file took its place.
    pub(crate) fn outcome(&self) -> Option<&Outcome> {
        self.0.get()
    }
}

/// The thread `nadir-disk`, which makes the writes that its [`Disk`]s are
/// given, one at a time, in the order of their line.
///
/// Dropping it waits until the last is made, however long the disk takes, so
/// that the game ends with none lost: drop it once the window has closed.
#[must_use = "the thread writes only while this lives"]
pub(crate) struct DiskThread {
    queue: Arc<Queue>,
    /// `None` if the system refused one.
    thread: Option<JoinHandle<()>>,
}

impl DiskThread {
    /// Starts the thread, which takes turns with the other runs of the game by
    /// the lock of the file `lock` ([`Turn`]): `None` for no turns.
    ///
    /// If the system refuses a thread, there is a warning, and each write is
    /// made on the thread that hands it over, in no turn.
    pub(crate) fn start(lock: Option<PathBuf>) -> Self {
        Self::start_with(lock, |thread, body| thread.spawn(body))
    }

    /// [`DiskThread::start`], with the thread started by `spawn`.
    fn start_with(
        lock: Option<PathBuf>,
        spawn: impl FnOnce(thread::Builder, Box<dyn FnOnce() + Send>) -> io::Result<JoinHandle<()>>,
    ) -> Self {
        let queue = Arc::new(Queue::default());
        let served = Arc::clone(&queue);
        let named = thread::Builder::new().name("nadir-disk".to_string());
        let thread = spawn(named, Box::new(move || served.serve(lock)))
            .inspect_err(|error| {
                warn!(
                    "no thread to write the saves and the settings, so the game waits for the \
                     disk as it writes them: {error}"
                );
            })
            .ok();
        Self { queue, thread }
    }

    /// What hands writes to this thread.
    pub(crate) fn disk(&self) -> Disk {
        Disk(self.thread.is_some().then(|| Arc::clone(&self.queue)))
    }
}

impl Drop for DiskThread {
    fn drop(&mut self) {
        let Some(thread) = self.thread.take() else {
            return;
        };
        let left = self.queue.close();
        if left > 0 {
            info!("files still to be written before the game ends: {left}");
        }
        if thread.join().is_err() {
            error!("the thread that writes the saves and the settings panicked");
        }
    }
}

/// A write to be made.
struct Job {
    path: PathBuf,
    write: Box<dyn FnOnce() -> Outcome + Send>,
    outcome: Arc<OnceLock<Outcome>>,
}

/// The writes on their way to the [`DiskThread`].
#[derive(Default)]
struct Queue {
    /// Never held while a write is made.
    line: Mutex<Line>,
    /// Wakes the thread: a write came, or no more will.
    wake: Condvar,
}

#[derive(Default)]
struct Line {
    /// The writes that have not begun, the next first, each of another file.
    waiting: VecDeque<Job>,
    /// Whether the thread is making one.
    writing: bool,
    /// Whether the thread ends once none waits.
    closed: bool,
}

impl Queue {
    fn lock(&self) -> MutexGuard<'_, Line> {
        // Nothing panics while holding it, but a poisoned line is still the
        // line.
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `job` in the line, in place of one of its file that waits there.
    /// Gives it back if the thread takes no more.
    fn push(&self, job: Job) -> Result<(), Job> {
        let mut line = self.lock();
        if line.closed {
            return Err(job);
        }
        let same = line.waiting.iter_mut().find(|it| it.path == job.path);
        let replaced = match same {
            Some(waiting) => Some(mem::replace(waiting, job)),
            None => {
                line.waiting.push_back(job);
                None
            }
        };
        drop(line);
        self.wake.notify_one();
        // Dropped with no lock held: it may hold the whole of a save.
        drop(replaced);
        Ok(())
    }

    /// Lets no more writes in, and lets the thread end once it has made
    /// those that are. Returns how many it has still to finish.
    fn close(&self) -> usize {
        let mut line = self.lock();
        line.closed = true;
        let left = line.waiting.len() + usize::from(line.writing);
        drop(line);
        self.wake.notify_one();
        left
    }

    /// The thread's work: makes each write that comes, until the queue is
    /// closed and none waits.
    ///
    /// It waits for its turn, by the lock of the file `lock`, with the writes
    /// still in the line, where later ones can take their places, and keeps it
    /// until none is left.
    fn serve(&self, mut lock: Option<PathBuf>) {
        while self.any_waits() {
            let turn = lock.as_deref().and_then(|path| {
                Turn::wait(path)
                    .inspect_err(|error| {
                        warn!(
                            "two runs of the game at once could undo each other's saves: {} \
                             cannot be locked: {error}",
                            path.display()
                        );
                    })
                    .ok()
            });
            if turn.is_none() {
                // One warning is enough.
                lock = None;
            }
            while let Some(job) = self.begin() {
                job.make();
            }
            drop(turn);
        }
    }

    /// Waits until a write is in the line: `false` once the queue is closed
    /// and none will be.
    fn any_waits(&self) -> bool {
        let mut line = self.lock();
        while line.waiting.is_empty() && !line.closed {
            line = self.wake.wait(line).unwrap_or_else(PoisonError::into_inner);
        }
        !line.waiting.is_empty()
    }

    /// Takes the next write from the line, once the one before it is made.
    fn begin(&self) -> Option<Job> {
        let mut line = self.lock();
        let job = line.waiting.pop_front();
        line.writing = job.is_some();
        job
    }
}

/// A run's turn to write its files: it holds the lock of a file that the runs
/// of a game share, until this is dropped or the run ends, however it ends.
struct Turn(File);

impl Turn {
    /// Waits until no other run holds the lock of the file `path`, which this
    /// makes if there is none.
    fn wait(path: &Path) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => return Ok(Self(file)),
            Err(TryLockError::WouldBlock) => info!(
                "another run of the game is still writing its files, so this one's wait: {} is \
                 locked",
                path.display()
            ),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        loop {
            match file.lock() {
                Ok(()) => return Ok(Self(file)),
                // A signal came to the thread.
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Closing the file lets go of the lock too, but Windows may take its
        // time over that.
        let _ = self.0.unlock();
    }
}

impl Job {
    /// Makes the write on the disk's thread. One that panics is a failed
    /// one, so that those after it are still made.
    fn make(self) {
        // Unwind safe: the function is used up, and what it holds goes with
        // it.
        let outcome = catch_unwind(AssertUnwindSafe(self.write)).unwrap_or_else(|_| {
            // The panic hook has said what happened, and where.
            let reason = format!("writing {} panicked", self.path.display());
            error!("{reason}");
            Err(reason)
        });
        // Nothing else sets it: the job is only here.
        let _ = self.outcome.set(outcome);
    }
}

#[cfg(test)]
pub(crate) mod tests;
