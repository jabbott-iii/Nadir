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

//! The worker threads that read and decode assets, and the [`Gate`] that
//! bounds how far ahead of the main thread they may read.

use std::num::NonZero;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SendError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use nadir_core::log::warn;

/// Work for a worker, given the [`Permit`] its worker took for it: it
/// reports its own result, and keeps the permit with what it read.
pub(crate) type Job = Box<dyn FnOnce(Permit) + Send>;

/// A place among the reads the workers may hold at once ([`Gate`]): a
/// worker takes one before a job reads its file, and the job's result
/// keeps it until the main thread has made the asset, or dropped the
/// result. Dropping it gives the place back.
pub(crate) struct Permit(Option<Arc<Gate>>);

impl Permit {
    /// A permit that holds no place: for a file read on the thread that
    /// asks for it, which no worker reads ahead.
    pub(crate) fn free() -> Self {
        Self(None)
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(gate) = self.0.take() {
            gate.give_back();
        }
    }
}

/// How many reads the workers may hold at once: being read, being decoded,
/// or decoded and waiting for the main thread to make them (ADR-0103). A
/// worker waits for a place before it runs a job, so that a main thread
/// that stops making assets holds at most this many decoded ones.
///
/// While the main thread itself waits for the workers
/// ([`Gate::waiting`]), places are taken past the limit: it waits for
/// files queued behind those it has not made, which would otherwise never
/// be read.
pub(crate) struct Gate {
    state: Mutex<GateState>,
    /// Told when a place is given back, the limit rises, a wait starts, or
    /// the pool is dropped.
    changed: Condvar,
}

struct GateState {
    /// The places taken.
    held: usize,
    /// The most places that may be taken while no wait is under way: 1 at
    /// least.
    limit: usize,
    /// How many of the main thread's waits are under way.
    waits: usize,
    /// Set when the pool is dropped, so that no worker waits for a place
    /// that the assets, dropped after the workers, still hold.
    closed: bool,
}

impl Gate {
    /// A gate of `limit` places, or 1 if `limit` is 0.
    pub(crate) fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(GateState {
                held: 0,
                limit: limit.max(1),
                waits: 0,
                closed: false,
            }),
            changed: Condvar::new(),
        })
    }

    /// The state. Nothing panics while holding it, but a poisoned state is
    /// still the state.
    fn state(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a place, once one is free, or at once while the main thread
    /// waits or once the pool is dropped.
    fn take(self: &Arc<Self>) -> Permit {
        let mut state = self.state();
        while state.held >= state.limit && state.waits == 0 && !state.closed {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.held += 1;
        Permit(Some(Arc::clone(self)))
    }

    fn give_back(&self) {
        let mut state = self.state();
        state.held = state.held.saturating_sub(1);
        // Every worker that waits, waits for the same thing: one place
        // frees one of them.
        self.changed.notify_one();
    }

    /// The most places that may be taken while the main thread does not
    /// wait.
    pub(crate) fn limit(&self) -> usize {
        self.state().limit
    }

    /// Sets [`Gate::limit`], 1 at least.
    pub(crate) fn set_limit(&self, limit: usize) {
        self.state().limit = limit.max(1);
        self.changed.notify_all();
    }

    /// Lets the workers take places past the limit until the guard is
    /// dropped: for the main thread, while it waits for them.
    pub(crate) fn waiting(&self) -> Waiting<'_> {
        self.state().waits += 1;
        self.changed.notify_all();
        Waiting(self)
    }

    /// Lets every worker that waits for a place, or will, take one at once.
    fn close(&self) {
        self.state().closed = true;
        self.changed.notify_all();
    }
}

/// A wait of the main thread's under way: [`Gate::waiting`].
pub(crate) struct Waiting<'a>(&'a Gate);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.waits = state.waits.saturating_sub(1);
    }
}

/// A few threads that take jobs, in the order they were given, from one
/// queue (`docs/01-architecture.md`, "Threading model"), each once a
/// place in their [`Gate`] is free.
pub(crate) struct Workers {
    /// `None` when no thread could start: jobs then run on the caller's.
    jobs: Option<Sender<Job>>,
    threads: Vec<JoinHandle<()>>,
    /// Set when the pool is dropped: the jobs still queued are dropped
    /// unrun, since nothing waits for them.
    stop: Arc<AtomicBool>,
    gate: Arc<Gate>,
}

impl Workers {
    /// How many workers a server starts: two less than the cores, from 1 to
    /// 4. That leaves the main thread a core of its own and one to spare,
    /// for the audio thread, the GPU driver's and the rest of the system,
    /// so that none of them takes the main thread's core while assets load
    /// (ADR-0030).
    pub(crate) fn count() -> usize {
        let cores = thread::available_parallelism().map_or(1, NonZero::get);
        cores.saturating_sub(2).clamp(1, 4)
    }

    /// A pool of `count` threads, or of as many as could start, whose gate
    /// has twice as many places as threads started: each can read one file
    /// while the one it read last waits to be made.
    pub(crate) fn new(count: usize) -> Self {
        let (sender, receiver) = mpsc::channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        let stop = Arc::new(AtomicBool::new(false));
        let gate = Gate::new(count.saturating_mul(2));
        let mut threads = Vec::with_capacity(count);
        for index in 0..count {
            let (receiver, stop) = (Arc::clone(&receiver), Arc::clone(&stop));
            let gate = Arc::clone(&gate);
            let started = thread::Builder::new()
                .name(format!("nadir-assets-{index}"))
                .spawn(move || work(&receiver, &stop, &gate));
            match started {
                Ok(thread) => threads.push(thread),
                Err(error) => {
                    warn!("asset worker {index} could not start: {error}");
                    break;
                }
            }
        }
        if threads.is_empty() && count > 0 {
            warn!("no asset worker started: assets load on the thread that asks for them");
        }
        if threads.len() < count {
            gate.set_limit(threads.len().saturating_mul(2));
        }
        Self {
            jobs: (!threads.is_empty()).then_some(sender),
            threads,
            stop,
            gate,
        }
    }

    /// The gate the workers take their places from.
    pub(crate) fn gate(&self) -> &Gate {
        &self.gate
    }

    /// Queues `job` for the next free worker, which runs it once it has a
    /// place. With no worker, it runs now, with a [`Permit::free`]: the
    /// thread that asks for it reads nothing ahead.
    pub(crate) fn run(&self, job: Job) {
        match &self.jobs {
            Some(jobs) => {
                // Fails only if every worker has stopped, which they do only
                // when the pool is dropped.
                if let Err(SendError(job)) = jobs.send(job) {
                    job(Permit::free());
                }
            }
            None => job(Permit::free()),
        }
    }
}

/// A worker's loop: takes jobs until the queue closes, and runs each once
/// it has a place in `gate`.
fn work(jobs: &Mutex<Receiver<Job>>, stop: &AtomicBool, gate: &Arc<Gate>) {
    loop {
        // The lock is held only while waiting for a job, never while one
        // runs. Nothing can panic while holding it, but a poisoned queue is
        // still a queue.
        let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
        let Ok(job) = job else { return };
        // The place is taken once there is a job for it, so that an idle
        // worker holds none.
        let permit = gate.take();
        // The gate's lock orders this after the drop's store, so a worker
        // the drop let through sees it.
        if !stop.load(Ordering::Relaxed) {
            job(permit);
        }
    }
}

impl Drop for Workers {
    /// Closes the queue and the gate, and waits for the jobs that are
    /// running.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.gate.close();
        drop(self.jobs.take());
        for thread in self.threads.drain(..) {
            // A worker's jobs catch their own panics, so it ends cleanly;
            // if one did not, there is nothing left to do for it.
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Condvar;
    use std::sync::atomic::AtomicUsize;
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_server_starts_one_to_four_workers() {
        assert!((1..=4).contains(&Workers::count()));
    }

    #[test]
    fn jobs_run_on_the_workers_at_once() {
        let workers = Workers::new(3);
        assert_eq!(workers.threads.len(), 3);
        // Each job waits up to 10 s for the other two, so all three meet
        // only if they run at the same time. One run on this thread would
        // stop the others being queued until it gave up.
        let arrived = Arc::new((Mutex::new(0), Condvar::new()));
        let (done, finished) = mpsc::channel();
        let caller = thread::current().id();
        for _ in 0..3 {
            let (arrived, done) = (Arc::clone(&arrived), done.clone());
            workers.run(Box::new(move |_| {
                let (count, changed) = &*arrived;
                let mut count = count.lock().expect("the count");
                *count += 1;
                changed.notify_all();
                let (count, _) = changed
                    .wait_timeout_while(count, Duration::from_secs(10), |count| *count < 3)
                    .expect("the count");
                let met = *count == 3;
                done.send((thread::current().id() != caller, met))
                    .expect("the test waits");
            }));
        }
        for _ in 0..3 {
            let (elsewhere, met) = finished
                .recv_timeout(Duration::from_secs(30))
                .expect("every job finishes");
            assert!(elsewhere, "a job ran on the caller's thread");
            assert!(met, "the jobs did not run at the same time");
        }
    }

    #[test]
    fn with_no_worker_a_job_runs_at_once_on_the_callers_thread() {
        let workers = Workers::new(0);
        assert_eq!(workers.threads.len(), 0);
        let ran = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&ran);
        let caller = thread::current().id();
        workers.run(Box::new(move |_| {
            assert_eq!(thread::current().id(), caller);
            counter.fetch_add(1, Ordering::Relaxed);
        }));
        assert_eq!(ran.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn dropping_the_pool_waits_for_the_running_job() {
        let workers = Workers::new(1);
        let ran = Arc::new(AtomicUsize::new(0));
        let (started, running) = mpsc::channel();
        let (release, held) = mpsc::channel::<()>();
        {
            let ran = Arc::clone(&ran);
            workers.run(Box::new(move |_| {
                started.send(()).expect("the test waits");
                held.recv().expect("the test lets it go");
                ran.fetch_add(1, Ordering::Relaxed);
            }));
        }
        running
            .recv_timeout(Duration::from_secs(10))
            .expect("the job starts");
        let dropping = thread::spawn(move || drop(workers));
        // A drop that did not wait would be done long before this.
        thread::sleep(Duration::from_millis(50));
        assert!(!dropping.is_finished(), "the drop did not wait for the job");
        release.send(()).expect("the job waits");
        dropping.join().expect("the drop ends");
        assert_eq!(ran.load(Ordering::Relaxed), 1, "the drop ended first");
    }

    #[test]
    fn a_stopped_worker_drops_the_jobs_left_in_its_queue() {
        let (jobs, queue) = mpsc::channel::<Job>();
        let ran = Arc::new(AtomicUsize::new(0));
        for _ in 0..10 {
            let ran = Arc::clone(&ran);
            jobs.send(Box::new(move |_| {
                ran.fetch_add(1, Ordering::Relaxed);
            }))
            .expect("the queue is open");
        }
        drop(jobs);
        work(&Mutex::new(queue), &AtomicBool::new(true), &Gate::new(1));
        assert_eq!(ran.load(Ordering::Relaxed), 0);
        assert_eq!(Arc::strong_count(&ran), 1, "the jobs were dropped");
    }

    /// A pool of `count` workers whose gate has `limit` places, and the
    /// end of a channel that each job sends its permit on, in the order
    /// the jobs ran.
    fn holding(count: usize, limit: usize) -> (Workers, Sender<Permit>, Receiver<Permit>) {
        let workers = Workers::new(count);
        workers.gate().set_limit(limit);
        let (held, permits) = mpsc::channel();
        (workers, held, permits)
    }

    /// Queues a job that sends its permit on `held`, keeping its place.
    fn hold(workers: &Workers, held: &Sender<Permit>) {
        let held = held.clone();
        workers.run(Box::new(move |permit| {
            held.send(permit).expect("the test holds the permits");
        }));
    }

    const LONG: Duration = Duration::from_secs(10);
    const SHORT: Duration = Duration::from_millis(100);

    #[test]
    fn the_gate_has_twice_the_workers_places_and_one_at_least() {
        assert_eq!(Workers::new(3).gate().limit(), 6);
        assert_eq!(Workers::new(1).gate().limit(), 2);
        assert_eq!(Workers::new(0).gate().limit(), 1);
        let gate = Gate::new(4);
        gate.set_limit(0);
        assert_eq!(gate.limit(), 1);
    }

    #[test]
    fn a_worker_runs_a_job_past_the_limit_only_once_a_place_is_given_back() {
        let (workers, held, permits) = holding(2, 1);
        for _ in 0..3 {
            hold(&workers, &held);
        }
        let first = permits.recv_timeout(LONG).expect("the first job runs");
        assert!(
            permits.recv_timeout(SHORT).is_err(),
            "a second job ran while the only place was held"
        );
        drop(first);
        let second = permits.recv_timeout(LONG).expect("the second job runs");
        assert!(permits.recv_timeout(SHORT).is_err(), "the third ran too");
        drop(second);
        permits.recv_timeout(LONG).expect("the third job runs");
    }

    #[test]
    fn while_the_main_thread_waits_the_workers_run_past_the_limit() {
        let (workers, held, permits) = holding(2, 1);
        for _ in 0..2 {
            hold(&workers, &held);
        }
        let _first = permits.recv_timeout(LONG).expect("the first job runs");
        assert!(permits.recv_timeout(SHORT).is_err());
        let waiting = workers.gate().waiting();
        let _second = permits
            .recv_timeout(LONG)
            .expect("the second runs while the main thread waits");
        drop(waiting);
        // Two places are held now, past the limit: once the wait is over,
        // a job waits again.
        hold(&workers, &held);
        assert!(permits.recv_timeout(SHORT).is_err());
    }

    #[test]
    fn dropping_the_pool_lets_a_worker_that_waits_for_a_place_go() {
        let (workers, held, permits) = holding(1, 1);
        let ran = Arc::new(AtomicUsize::new(0));
        hold(&workers, &held);
        let first = permits.recv_timeout(LONG).expect("the first job runs");
        {
            let ran = Arc::clone(&ran);
            workers.run(Box::new(move |_| {
                ran.fetch_add(1, Ordering::Relaxed);
            }));
        }
        // The worker takes the second job, and waits for a place.
        thread::sleep(SHORT);
        let (dropped, done) = mpsc::channel();
        thread::spawn(move || {
            drop(workers);
            dropped.send(()).expect("the test waits");
        });
        done.recv_timeout(LONG)
            .expect("the drop did not wait for a place the first job holds");
        assert_eq!(ran.load(Ordering::Relaxed), 0, "the stopped job ran");
        drop(first);
    }

    #[test]
    fn a_permit_given_back_frees_its_place_and_a_free_permit_holds_none() {
        let gate = Gate::new(2);
        let first = gate.take();
        let second = gate.take();
        assert_eq!(gate.state().held, 2);
        drop(first);
        assert_eq!(gate.state().held, 1);
        drop(Permit::free());
        assert_eq!(gate.state().held, 1);
        drop(second);
        assert_eq!(gate.state().held, 0);
        // With no worker, a job runs on the caller's thread with a free
        // permit, so it never waits for a place.
        let workers = Workers::new(0);
        let gate_held = Arc::new(AtomicUsize::new(usize::MAX));
        let seen = Arc::clone(&gate_held);
        workers.run(Box::new(move |permit| {
            seen.store(usize::from(permit.0.is_some()), Ordering::Relaxed);
        }));
        assert_eq!(gate_held.load(Ordering::Relaxed), 0);
        assert_eq!(workers.gate().state().held, 0);
    }
}
