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

//! Jobs that run while the thread that started them goes on:
//! [`Background`] and [`BackgroundJob`].

use std::collections::VecDeque;
use std::fmt;
use std::mem;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use super::{Order, Payload, message};
use crate::log::error;

/// Starts jobs on a [`JobPool`](super::JobPool)'s workers, each of which
/// runs in the background while the thread that started it goes on. A handle
/// that is cheap to clone, from
/// [`JobPool::background`](super::JobPool::background).
///
/// The workers begin the jobs in the order they were started, each worker
/// one at a time. A worker that runs them is left out of the pool's loops
/// ([`JobPool::map_chunks`](super::JobPool::map_chunks)) until none waits, so
/// a long job holds up no loop.
///
/// The handle doesn't keep the pool. Dropping the pool waits for the jobs
/// that its workers have begun, and drops none of the results: a job no
/// worker began runs in [`BackgroundJob::wait`], as every job does with a
/// pool of no workers.
///
/// ```
/// use nadir_core::jobs::JobPool;
///
/// let pool = JobPool::new(1);
/// let words = vec!["north", "south"];
/// let job = pool.background().spawn("count", move || {
///     words.iter().map(|word| word.len()).sum::<usize>()
/// });
/// // The calling thread goes on with its own work, then asks for the sum.
/// assert_eq!(job.wait(), 10);
/// ```
#[derive(Clone)]
pub struct Background {
    backlog: Arc<Backlog>,
}

impl Background {
    pub(super) fn new(backlog: Arc<Backlog>) -> Self {
        Self { backlog }
    }

    /// Starts `function` in the background, on the pool's next free worker.
    /// `name` names the job in a panic. The result comes from
    /// [`BackgroundJob::wait`].
    ///
    /// Starting a job allocates; running it and waiting for it do not, but for
    /// what the function does.
    ///
    /// The function owns what it reads (`'static`), as the calling thread
    /// goes on meanwhile. What it gives must not depend on when it runs, or
    /// on which thread, if the program is to give the same results on every
    /// machine.
    pub fn spawn<T, F>(&self, name: &'static str, function: F) -> BackgroundJob<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let slot = Arc::new(Slot {
            name,
            state: Mutex::new(State::Waiting(Box::new(function))),
            done: Condvar::new(),
        });
        // Where std's locks are pthread's, as on macOS, a mutex and a condition
        // variable allocate when first used: here, then, so that running the
        // job and waiting for it allocate nothing.
        drop(slot.lock());
        slot.done.notify_one();
        self.backlog.push(Arc::clone(&slot) as Arc<dyn Task>);
        BackgroundJob {
            slot,
            backlog: Arc::clone(&self.backlog),
        }
    }

    /// Invites up to `most` of the pool's workers to share in `work`, and
    /// returns how many of them were free and are woken for it, without
    /// waiting for them. If fewer than `most` are free, the other invitations
    /// wait for the first workers to end what they do. `work` is called once
    /// for each invitation. A worker that is done early may make another's
    /// call.
    ///
    /// No more invitations to the same work wait at a time than `most`, or than
    /// the pool has workers, however often it is called.
    ///
    /// For work that threads take a piece of at a time from a list they
    /// share, as nadir-ecs's parallel schedule takes systems. The thread that
    /// invites takes pieces too, so it never waits for a worker to wake: it
    /// waits only for the pieces that others have begun. A worker that runs a
    /// background job, or was invited and has not finished, is not free, and
    /// one that calls `work` is left out of the pool's loops until it
    /// returns.
    ///
    /// A worker may call `work` long after this returns, when nothing is left
    /// to do, and `work` must then return at once. Dropping the pool drops
    /// the invitations that no worker has taken up. If `work` panics, the
    /// worker logs an error and goes on.
    ///
    /// Inviting allocates nothing while the list of what waits has room for
    /// more. It starts with room for two entries for each worker, so that two
    /// kinds of work can each invite every worker while none is free, and it
    /// grows when more waits. The jobs that no worker has begun wait there
    /// too.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    ///
    /// use nadir_core::jobs::JobPool;
    ///
    /// // A hundred pieces, taken one at a time by whichever thread is free.
    /// let (next, done) = (AtomicUsize::new(0), Arc::new(AtomicUsize::new(0)));
    /// let finished = Arc::clone(&done);
    /// let work: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
    ///     while next.fetch_add(1, Ordering::Relaxed) < 100 {
    ///         finished.fetch_add(1, Ordering::Release);
    ///     }
    /// });
    /// let pool = JobPool::new(3);
    /// assert!(pool.background().invite(&work, 3) <= 3);
    /// work();
    /// // Every piece is taken. A worker may still be finishing its last.
    /// while done.load(Ordering::Acquire) < 100 {
    ///     std::thread::yield_now();
    /// }
    /// ```
    pub fn invite(&self, work: &Arc<dyn Fn() + Send + Sync>, most: usize) -> usize {
        self.backlog.invite(work, most)
    }
}

impl fmt::Debug for Background {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Background")
            .field("waiting", &self.backlog.lock().jobs.len())
            .finish_non_exhaustive()
    }
}

/// A job that [`Background::spawn`] started, and the only way to its result.
///
/// Dropping it gives the job up: one that no worker has begun never runs, and
/// the result of one that runs is dropped as it ends.
#[must_use = "a job that is dropped is given up"]
pub struct BackgroundJob<T> {
    slot: Arc<Slot<T>>,
    backlog: Arc<Backlog>,
}

impl<T> BackgroundJob<T> {
    /// The job's result. If a worker runs the job, this waits for it to end;
    /// if none has begun it, the calling thread runs it.
    ///
    /// # Panics
    ///
    /// If the job's function panics, on whichever thread: with the job's name
    /// and the panic's message. The pool still works.
    #[track_caller]
    pub fn wait(self) -> T {
        let mut state = self.slot.lock();
        while matches!(*state, State::Running) {
            state = self
                .slot
                .done
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        let left = mem::replace(&mut *state, State::Taken);
        drop(state);
        let result = match left {
            State::Waiting(function) => {
                self.backlog.remove(&self.slot);
                // Unwind safe: the function is used up, and what it holds
                // goes with it.
                catch_unwind(AssertUnwindSafe(function))
            }
            State::Done(result) => result,
            State::Running | State::Taken => {
                unreachable!("the job has ended, and this handle alone takes its result")
            }
        };
        match result {
            Ok(value) => value,
            Err(payload) => panic!(
                "background job `{}` panicked: {}",
                self.slot.name,
                message(payload.as_ref())
            ),
        }
    }
}

impl<T> Drop for BackgroundJob<T> {
    /// Gives the job up, unless [`BackgroundJob::wait`] took its result.
    fn drop(&mut self) {
        // Dropped once the lock is let go: the function or the result may do
        // anything as they are.
        let left = mem::replace(&mut *self.slot.lock(), State::Taken);
        if matches!(left, State::Waiting(_)) {
            self.backlog.remove(&self.slot);
        }
    }
}

impl<T> fmt::Debug for BackgroundJob<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BackgroundJob")
            .field("name", &self.slot.name)
            .finish_non_exhaustive()
    }
}

/// What a job's handle and the pool share of it.
struct Slot<T> {
    name: &'static str,
    /// Never held while the job's function runs.
    state: Mutex<State<T>>,
    /// Told when a worker has run the job.
    done: Condvar,
}

/// Where a job is.
enum State<T> {
    /// No thread has begun it.
    Waiting(Box<dyn FnOnce() -> T + Send>),
    /// A worker runs it.
    Running,
    /// A worker has run it: its result, or its panic.
    Done(Result<T, Payload>),
    /// Its handle took the result or the function, or gave the job up.
    Taken,
}

impl<T> Slot<T> {
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        // Nothing panics while holding it, but a poisoned state is still the
        // state.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A [`Slot`] of any type, as the pool holds it.
trait Task: Send + Sync {
    /// Runs the job on a worker's thread, if it still waits. Never panics.
    fn run(&self);
}

impl<T: Send> Task for Slot<T> {
    fn run(&self) {
        let function = {
            let mut state = self.lock();
            match mem::replace(&mut *state, State::Running) {
                State::Waiting(function) => function,
                // The handle has it, and is about to take it off the backlog.
                other => {
                    *state = other;
                    return;
                }
            }
        };
        // Unwind safe: the function is used up, and what it holds goes with
        // it.
        let result = catch_unwind(AssertUnwindSafe(function));
        let mut state = self.lock();
        if matches!(*state, State::Running) {
            *state = State::Done(result);
            self.done.notify_one();
            return;
        }
        drop(state);
        // Given up while it ran. A result that panics as it is dropped must
        // not end the worker, and no one is left to tell.
        let _ = catch_unwind(AssertUnwindSafe(|| drop(result)));
    }
}

/// What waits for a worker.
enum Waits {
    /// A background job that no thread has begun.
    Job(Arc<dyn Task>),
    /// An invitation to share in some work ([`Background::invite`]).
    Invitation(Arc<dyn Fn() + Send + Sync>),
}

/// The background jobs of a pool that no thread has begun, and the
/// invitations that no worker has taken up.
///
/// A job leaves it when a worker begins it, or its handle is waited on or
/// dropped, so it holds no more jobs than there are handles. It holds no more
/// invitations to the same work than there are workers.
pub(super) struct Backlog {
    waiting: Mutex<Waiting>,
    /// Whether each worker runs what waits here, or has been told to. Changed
    /// only while `waiting` is held.
    busy: Box<[AtomicBool]>,
}

struct Waiting {
    /// The oldest first.
    jobs: VecDeque<Waits>,
    /// Each worker's queue, to wake it. None in a pool without workers, or
    /// once the pool is dropped.
    workers: Vec<SyncSender<Order>>,
}

impl Backlog {
    /// The backlog of a pool that is to have `workers` workers, once
    /// [`Backlog::open`] gives it their queues.
    pub(super) fn new(workers: usize) -> Self {
        Self {
            waiting: Mutex::new(Waiting {
                // Room for two works to each invite every worker while none
                // is free, as an app's ticks and its frames do under the
                // parallel schedule. A list that grew to hold them would
                // allocate in whichever tick first finds the workers so late.
                jobs: VecDeque::with_capacity(2 * workers),
                workers: Vec::new(),
            }),
            busy: (0..workers).map(|_| AtomicBool::new(false)).collect(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Waiting> {
        // Nothing panics while holding it, but a poisoned backlog is still
        // the backlog.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets the workers whose queues are `workers` take jobs. Each queue has
    /// room for one [`Order::Background`] beside its chunks.
    pub(super) fn open(&self, workers: Vec<SyncSender<Order>>) {
        self.lock().workers = workers;
    }

    /// Lets go of the workers' queues, the invitations, and the jobs that
    /// wait: their handles run them.
    pub(super) fn close(&self) {
        let mut waiting = self.lock();
        waiting.workers.clear();
        waiting.jobs.clear();
    }

    /// Whether `worker` runs what waits here. A loop that reads this a moment
    /// late still ends with the same result: it does without a worker that is
    /// free again, or waits for a job that began meanwhile.
    pub(super) fn is_busy(&self, worker: usize) -> bool {
        self.busy[worker].load(Ordering::Relaxed)
    }

    /// Adds `job`, and wakes a worker for it if one is free.
    fn push(&self, job: Arc<dyn Task>) {
        let mut waiting = self.lock();
        if waiting.workers.is_empty() {
            return;
        }
        waiting.jobs.push_back(Waits::Job(job));
        self.wake_one(&waiting);
    }

    /// Makes sure that `most` invitations to `work` wait, or one for each
    /// worker if those are fewer, and wakes a free worker for each it adds.
    /// Says how many it woke.
    fn invite(&self, work: &Arc<dyn Fn() + Send + Sync>, most: usize) -> usize {
        let mut waiting = self.lock();
        // A worker may already be on its way for these.
        let already = waiting
            .jobs
            .iter()
            .filter(|waits| matches!(waits, Waits::Invitation(other) if Arc::ptr_eq(other, work)))
            .count();
        let mut woken = 0;
        for _ in already..most.min(waiting.workers.len()) {
            // Added even if no worker is free: one that has just ended its
            // share still counts as busy until it finds that nothing waits.
            waiting.jobs.push_back(Waits::Invitation(Arc::clone(work)));
            woken += usize::from(self.wake_one(&waiting));
        }
        woken
    }

    /// Wakes a worker that is free to run what waits here, which it reads
    /// once `waiting` is let go. Says whether there was one.
    fn wake_one(&self, waiting: &Waiting) -> bool {
        // The last that is free, as a loop of few chunks gives them to the
        // first.
        let free = (0..waiting.workers.len())
            .rev()
            .find(|&worker| !self.is_busy(worker));
        let Some(worker) = free else {
            return false;
        };
        // Relaxed: `waiting`'s lock orders every change.
        self.busy[worker].store(true, Ordering::Relaxed);
        // Never waits: a worker gets no second order before it has carried
        // out the first, and its queue has room for one. The worker runs
        // until its queue closes, which `close` does.
        waiting.workers[worker]
            .send(Order::Background)
            .expect("a worker runs until the pool is dropped");
        true
    }

    /// Takes `job` off the backlog, if it is there.
    fn remove<T>(&self, job: &Arc<Slot<T>>) {
        let mut waiting = self.lock();
        let place = waiting.jobs.iter().position(|waits| match waits {
            Waits::Job(other) => ptr::addr_eq(Arc::as_ptr(other), Arc::as_ptr(job)),
            Waits::Invitation(_) => false,
        });
        if let Some(place) = place {
            waiting.jobs.remove(place);
        }
    }

    /// Runs what waits on the thread of `worker`, until nothing does.
    pub(super) fn work(&self, worker: usize) {
        loop {
            let waits = {
                let mut waiting = self.lock();
                let Some(job) = waiting.jobs.pop_front() else {
                    self.busy[worker].store(false, Ordering::Relaxed);
                    return;
                };
                job
            };
            match waits {
                Waits::Job(job) => job.run(),
                Waits::Invitation(work) => {
                    // Unwind safe: this thread holds nothing of the work's,
                    // which is shared, so whatever it locks tells the others.
                    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| work())) {
                        error!(
                            "job worker {worker}: shared work panicked: {}",
                            message(payload.as_ref())
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
