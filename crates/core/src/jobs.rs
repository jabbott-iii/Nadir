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

//! Worker threads that share the work of one heavy loop, or run a job in the
//! background: [`JobPool`].
//!
//! A pool starts its workers once and keeps them, and
//! [`JobPool::map_chunks`] splits a loop over a slice across them and the
//! thread that calls it. The result has the same bits with any number of
//! workers, none included, so a simulation that uses a pool replays alike on
//! every machine (ADR-0128).
//!
//! [`JobPool::background`] starts work that takes longer than its caller can
//! wait ([`Background::spawn`]): a worker runs it while the caller goes on,
//! until the caller asks for the result ([`BackgroundJob::wait`]).
//! [`Background::invite`] asks workers to share in work of the caller's own.
//!
//! It is a module of its own because nadir-ecs and nadir-collision may
//! depend on this crate alone.

use std::any::Any;
use std::fmt;
use std::io;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread::{self, JoinHandle};

use crate::log::warn;
use crate::profile::WorkerRecords;

mod background;

use background::Backlog;
pub use background::{Background, BackgroundJob};

/// The most chunks a loop is split into.
///
/// More chunks spread uneven work better, and fewer cost less to hand out.
/// It is the same on every machine, as the chunks must not depend on the
/// number of workers.
const MOST_CHUNKS: usize = 64;

/// The most workers a pool starts: with the calling thread, one for each
/// chunk. More could never all be busy.
const MOST_WORKERS: usize = MOST_CHUNKS - 1;

/// How many chunks each worker holds at once: the one it runs, and one that
/// waits, so that a worker does not stand idle while the calling thread is
/// busy with a chunk of its own.
const CHUNKS_EACH: usize = 2;

/// What a panic carries.
type Payload = Box<dyn Any + Send>;

/// What a worker's thread runs.
type Body = Box<dyn FnOnce() + Send>;

/// Worker threads that share the work of a heavy loop, or run jobs in the
/// background.
///
/// The workers start in [`JobPool::new`] and stop when the pool is dropped,
/// which waits for them, and so for the background jobs they have begun.
/// Between loops and jobs they sleep.
///
/// The pool is `Sync`, but its workers share one loop at a time. A loop that
/// starts while they share another, on another thread or inside the other's
/// function, runs on the thread that called it, with the same result.
///
/// ```
/// use std::sync::Arc;
///
/// use nadir_core::jobs::JobPool;
///
/// // Three workers, and the thread that calls.
/// let pool = JobPool::new(3);
///
/// // What every element reads travels in the closure, behind an `Arc`.
/// let gravity = Arc::new([0.0_f32, 9.8]);
/// let speeds: Vec<[f32; 2]> = (0..1000).map(|i| [i as f32, 0.0]).collect();
/// let mut faster = vec![[0.0; 2]; speeds.len()];
/// pool.map_chunks("fall", &speeds, &mut faster, {
///     let gravity = Arc::clone(&gravity);
///     move |speed| [speed[0] + gravity[0], speed[1] + gravity[1]]
/// });
/// assert_eq!(faster[7], [7.0, 9.8]);
/// ```
pub struct JobPool {
    /// Held by the call whose loop the workers share.
    crew: Mutex<Crew>,
    /// The background jobs that wait for a worker.
    backlog: Arc<Backlog>,
    threads: Vec<JoinHandle<()>>,
}

impl JobPool {
    /// Starts a pool of `workers` threads, 63 at most, since a loop is never
    /// split into more than 64 chunks. With 0, no thread starts, and every
    /// loop runs on the thread that calls.
    ///
    /// If the system refuses a thread, the pool logs a warning and goes on
    /// with those that started ([`JobPool::workers`]): a loop's result does
    /// not depend on their number.
    pub fn new(workers: usize) -> Self {
        Self::start(workers, |thread, body| thread.spawn(body))
    }

    /// [`JobPool::new`], with each worker's thread started by `spawn`.
    fn start(
        workers: usize,
        mut spawn: impl FnMut(thread::Builder, Body) -> io::Result<JoinHandle<()>>,
    ) -> Self {
        let workers = workers.min(MOST_WORKERS);
        // Room for every chunk that can be out at once, so that a worker
        // never waits to hand one back.
        let (finished, done) = sync_channel(workers * CHUNKS_EACH);
        let backlog = Arc::new(Backlog::new(workers));
        let mut queues = Vec::with_capacity(workers);
        let mut threads = Vec::with_capacity(workers);
        for index in 0..workers {
            // Room for the chunks, and for an order to run background jobs.
            let (queue, orders) = sync_channel(CHUNKS_EACH + 1);
            let finished = finished.clone();
            let jobs = Arc::clone(&backlog);
            let records = WorkerRecords::new();
            let thread = thread::Builder::new().name(format!("nadir-jobs-{index}"));
            let body = move || {
                records.record_here();
                work(index, &orders, &finished, &jobs);
            };
            match spawn(thread, Box::new(body)) {
                Ok(thread) => {
                    queues.push(queue);
                    threads.push(thread);
                }
                Err(error) => {
                    warn!("job worker {index} of {workers} could not start: {error}");
                    break;
                }
            }
        }
        backlog.open(queues.clone());
        let crew = Crew {
            queues,
            backlog: Arc::clone(&backlog),
            done,
            spare: Vec::with_capacity(workers * CHUNKS_EACH),
        };
        Self {
            crew: Mutex::new(crew),
            backlog,
            threads,
        }
    }

    /// How many worker threads the pool has. The thread that calls
    /// [`JobPool::map_chunks`] works too, and is not counted.
    pub fn workers(&self) -> usize {
        self.threads.len()
    }

    /// A handle that starts background jobs on the pool's workers.
    pub fn background(&self) -> Background {
        Background::new(Arc::clone(&self.backlog))
    }

    /// Sets each element of `output` to `function` of the element of `input`
    /// at the same place, sharing the work between the workers and the
    /// calling thread. Returns once every element is written. `name` names
    /// the loop in a panic.
    ///
    /// The input is split into at most 64 chunks of one length, though the
    /// last may be shorter. The length depends on the input's alone. Each
    /// chunk runs a clone of `function` of its own, from its first element to
    /// its last.
    /// So the output has the same bits with any number of workers, as long as
    /// `function` gives the same value for the same element: one that reads
    /// a clock, or a counter that other threads change, does not.
    ///
    /// # What the elements and the function may hold
    ///
    /// A chunk's input is copied into a buffer that its worker owns, and its
    /// output is copied back. Lending the caller's slices to threads that
    /// outlive the call would need `unsafe`. This is why the elements are
    /// `Copy`, and why neither they nor `function` may borrow (`'static`):
    /// data that every element reads goes into `function` behind an
    /// [`Arc`]. Every clone of `function` is dropped before
    /// the call returns, so an `Arc` held nowhere else is the caller's alone
    /// again.
    ///
    /// # Cost
    ///
    /// The pool keeps its buffers for the next loop of the same types, so a
    /// loop allocates nothing once the pool is warm: once a loop of its types
    /// and length has run, and each worker has waited for work once.
    /// `function` and its clones may allocate.
    ///
    /// Waking the workers takes tens of microseconds, so a loop shorter than
    /// about 50 µs is faster on one thread, without a pool.
    ///
    /// The workers that run background jobs ([`JobPool::background`]), or
    /// share in other work ([`Background::invite`]), are left out of the
    /// loop. If all of them do, the calling thread runs it alone.
    ///
    /// # Panics
    ///
    /// - If `input` and `output` differ in length.
    /// - If `function` panics, or cloning it does. The panic is caught on
    ///   the thread it happens on, the chunks already handed out finish, and
    ///   the call panics with `name` and the message of the first element,
    ///   in the input's order, whose call panicked, whatever the number of
    ///   workers. Some of `output` is then written and some is not. The pool
    ///   still works.
    #[track_caller]
    pub fn map_chunks<T, U, F>(
        &self,
        name: &'static str,
        input: &[T],
        output: &mut [U],
        function: F,
    ) where
        T: Copy + Send + 'static,
        U: Copy + Send + 'static,
        F: Fn(&T) -> U + Clone + Send + 'static,
    {
        assert_eq!(
            input.len(),
            output.len(),
            "job `{name}`: the input and the output differ in length"
        );
        let mut job = Job {
            input,
            output,
            function,
            chunk_len: chunk_len(input.len()),
            next: 0,
            panic: None,
        };
        // With one chunk there is nothing to share.
        let mut crew = if job.chunk_len < input.len() {
            self.crew()
        } else {
            None
        };
        if let Some(crew) = &mut crew {
            job.share(crew);
        }
        // The crew is held until the last chunk has run too, so that a loop
        // inside this one never gets it, whichever chunk it is in.
        job.run_the_rest();
        drop(crew);
        if let Some((_, payload)) = job.panic {
            panic!("job `{name}` panicked: {}", message(payload.as_ref()));
        }
    }

    /// The crew, unless the pool has no workers or another call holds it.
    fn crew(&self) -> Option<MutexGuard<'_, Crew>> {
        if self.threads.is_empty() {
            return None;
        }
        match self.crew.try_lock() {
            Ok(crew) => Some(crew),
            // Nothing panics while holding it (`Job::share` catches what the
            // loop's function does), but a poisoned crew is still the crew.
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

impl Drop for JobPool {
    /// Closes the workers' queues, which ends them, and waits for them.
    fn drop(&mut self) {
        let crew = self.crew.get_mut().unwrap_or_else(PoisonError::into_inner);
        crew.queues.clear();
        self.backlog.close();
        for thread in self.threads.drain(..) {
            // A worker catches its chunks' panics, so it ends cleanly; if one
            // did not, there is nothing left to do for it.
            let _ = thread.join();
        }
    }
}

impl fmt::Debug for JobPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JobPool")
            .field("workers", &self.workers())
            .finish_non_exhaustive()
    }
}

/// How many elements each chunk of an input of `len` has, but the last,
/// which may have fewer: the fewest that make at most [`MOST_CHUNKS`]
/// chunks.
fn chunk_len(len: usize) -> usize {
    len.div_ceil(MOST_CHUNKS)
}

/// The text of a panic's `payload`: what `panic!` was given.
fn message(payload: &(dyn Any + Send)) -> &str {
    if let Some(text) = payload.downcast_ref::<&'static str>() {
        text
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text
    } else {
        "a payload that is not text"
    }
}

/// What a worker is told to do.
enum Order {
    /// Run a loop's chunk, and hand it back.
    Chunk(Box<dyn Work>),
    /// Run background jobs, and take up invitations, until none waits.
    Background,
}

/// The loop of the worker `index`: carries out the orders of its queue, until
/// the queue closes.
fn work(
    index: usize,
    orders: &Receiver<Order>,
    finished: &SyncSender<Box<dyn Work>>,
    backlog: &Backlog,
) {
    while let Ok(order) = orders.recv() {
        match order {
            Order::Chunk(mut chunk) => {
                chunk.run();
                // Fails only if the pool is gone, and the queue is then
                // closed too.
                if finished.send(chunk).is_err() {
                    return;
                }
            }
            Order::Background => backlog.work(index),
        }
    }
}

/// The calling thread's side of the workers.
struct Crew {
    /// Each worker's queue, with room for [`CHUNKS_EACH`] chunks and an order
    /// to run background jobs.
    queues: Vec<SyncSender<Order>>,
    /// Which workers run background jobs, and get no chunk.
    backlog: Arc<Backlog>,
    /// The chunks the workers have run.
    done: Receiver<Box<dyn Work>>,
    /// Chunks of earlier loops, kept for their buffers. A loop uses those of
    /// its own types.
    spare: Vec<Box<dyn Work>>,
}

/// A [`Chunk`] of any types, as the channels carry it.
trait Work: Any + Send {
    /// Runs the chunk, on its worker's thread. Never panics.
    fn run(&mut self);
}

/// A part of a loop, copied out of the caller's slices for a worker.
struct Chunk<T, U, F> {
    /// The index of the worker it was given to.
    worker: usize,
    /// The place in the loop of its first element.
    start: usize,
    input: Vec<T>,
    output: Vec<U>,
    /// `None` once it has run, so that what the function holds is dropped
    /// before the chunk is handed back.
    function: Option<F>,
    /// The panic that stopped it.
    panic: Option<Payload>,
}

impl<T, U, F> Work for Chunk<T, U, F>
where
    T: Copy + Send + 'static,
    U: Copy + Send + 'static,
    F: Fn(&T) -> U + Send + 'static,
{
    fn run(&mut self) {
        // Unwind safe: a chunk that panicked is only read for its panic, and
        // cleared before it is used again.
        let ran = catch_unwind(AssertUnwindSafe(|| {
            if let Some(function) = self.function.take() {
                self.output.extend(self.input.iter().map(function));
            }
        }));
        self.panic = ran.err();
    }
}

/// One call of [`JobPool::map_chunks`].
struct Job<'a, T, U, F> {
    input: &'a [T],
    output: &'a mut [U],
    function: F,
    chunk_len: usize,
    /// The place of the first element that no thread has been given.
    next: usize,
    /// The panic met so far whose chunk comes first, and that chunk's start.
    ///
    /// Chunks are given out in order, and one given out always runs. So when
    /// a chunk panics, every chunk before it runs too, and once they have,
    /// this is the first panic there is, whichever thread was faster.
    panic: Option<(usize, Payload)>,
}

impl<T, U, F> Job<'_, T, U, F>
where
    T: Copy + Send + 'static,
    U: Copy + Send + 'static,
    F: Fn(&T) -> U + Clone + Send + 'static,
{
    /// The next chunk to give out: `None` when there are no more, or once a
    /// chunk has panicked.
    fn next_chunk(&mut self) -> Option<Range<usize>> {
        if self.panic.is_some() || self.next >= self.input.len() {
            return None;
        }
        let start = self.next;
        self.next = start.saturating_add(self.chunk_len).min(self.input.len());
        Some(start..self.next)
    }

    /// The next chunk to give to a worker. The last one is left to the
    /// calling thread, which would only wait for it otherwise. So a worker's
    /// chunks all have the same length.
    fn next_for_worker(&mut self) -> Option<Range<usize>> {
        if self.input.len() - self.next <= self.chunk_len {
            return None;
        }
        self.next_chunk()
    }

    /// Runs `chunk` on the calling thread, straight from the input into the
    /// output.
    fn run(&mut self, chunk: Range<usize>) {
        let start = chunk.start;
        // Unwind safe: `output` is documented as partly written after a
        // panic.
        let ran = catch_unwind(AssertUnwindSafe(|| {
            let function = self.function.clone();
            let elements = self.input[chunk.clone()].iter();
            for (value, element) in self.output[chunk].iter_mut().zip(elements) {
                *value = function(element);
            }
        }));
        if let Err(payload) = ran {
            self.panicked(start, payload);
        }
    }

    /// Runs the chunks that are left on the calling thread.
    fn run_the_rest(&mut self) {
        while let Some(chunk) = self.next_chunk() {
            self.run(chunk);
        }
    }

    /// Keeps `payload`, of the chunk that starts at `start`, if that chunk
    /// comes before the one whose panic is kept.
    fn panicked(&mut self, start: usize, payload: Payload) {
        if self.panic.as_ref().is_none_or(|&(first, _)| start < first) {
            self.panic = Some((start, payload));
        }
    }

    /// Shares the loop with the workers: gives each its first chunks, then
    /// runs chunks on the calling thread, giving a worker another as soon as
    /// it hands one back. A worker that runs background jobs gets none, as the
    /// loop would wait for them. Returns once every chunk given out is back,
    /// when some may be left to run: one, or more if workers went to
    /// background jobs.
    fn share(&mut self, crew: &mut Crew) {
        // How many chunks the workers hold.
        let mut out = 0;
        // A first chunk for every worker, before any gets a second.
        for _ in 0..CHUNKS_EACH {
            for worker in 0..crew.queues.len() {
                if crew.backlog.is_busy(worker) {
                    continue;
                }
                let Some(place) = self.next_for_worker() else {
                    break;
                };
                let mut chunk = crew.spare_chunk();
                chunk.worker = worker;
                self.fill(&mut chunk, place);
                crew.send(chunk);
                out += 1;
            }
        }
        while out > 0 {
            // The calling thread waits only once there is no chunk left for
            // it to run.
            let work = match crew.done.try_recv() {
                Ok(work) => work,
                Err(_) => match self.next_chunk() {
                    Some(place) => {
                        self.run(place);
                        continue;
                    }
                    None => crew
                        .done
                        .recv()
                        .expect("a worker runs until the pool is dropped"),
                },
            };
            let mut chunk = own(work);
            self.collect(&mut chunk);
            let place = if crew.backlog.is_busy(chunk.worker) {
                None
            } else {
                self.next_for_worker()
            };
            match place {
                Some(place) => {
                    self.fill(&mut chunk, place);
                    crew.send(chunk);
                }
                None => {
                    crew.spare.push(chunk);
                    out -= 1;
                }
            }
        }
    }

    /// Copies `place` of the input into `chunk`, ready to run.
    ///
    /// If cloning the function panics, that is the chunk's panic, and the
    /// chunk has no function: running it does nothing.
    fn fill(&mut self, chunk: &mut Chunk<T, U, F>, place: Range<usize>) {
        chunk.start = place.start;
        chunk.input.clear();
        chunk.input.extend_from_slice(&self.input[place.clone()]);
        chunk.output.clear();
        // Unwind safe: the function is not used again after a panic.
        match catch_unwind(AssertUnwindSafe(|| self.function.clone())) {
            Ok(function) => chunk.function = Some(function),
            Err(payload) => self.panicked(place.start, payload),
        }
    }

    /// Copies the output of `chunk`, which has run, into its place, or keeps
    /// its panic.
    fn collect(&mut self, chunk: &mut Chunk<T, U, F>) {
        match chunk.panic.take() {
            Some(payload) => self.panicked(chunk.start, payload),
            None => {
                let place = chunk.start..chunk.start + chunk.output.len();
                self.output[place].copy_from_slice(&chunk.output);
            }
        }
    }
}

impl Crew {
    /// Gives `chunk` to its worker, whose queue has room for it: a worker
    /// never holds more than [`CHUNKS_EACH`].
    fn send<T, U, F>(&self, chunk: Box<Chunk<T, U, F>>)
    where
        T: Copy + Send + 'static,
        U: Copy + Send + 'static,
        F: Fn(&T) -> U + Send + 'static,
    {
        self.queues[chunk.worker]
            .send(Order::Chunk(chunk))
            .expect("a worker runs until the pool is dropped");
    }

    /// A chunk of an earlier loop of these types, or a new one.
    fn spare_chunk<T, U, F>(&mut self) -> Box<Chunk<T, U, F>>
    where
        T: Copy + Send + 'static,
        U: Copy + Send + 'static,
        F: Fn(&T) -> U + Send + 'static,
    {
        let ours = self.spare.iter().position(|work| {
            let work: &dyn Any = work.as_ref();
            work.is::<Chunk<T, U, F>>()
        });
        match ours {
            Some(index) => own(self.spare.swap_remove(index)),
            None => Box::new(Chunk {
                worker: 0,
                start: 0,
                input: Vec::new(),
                output: Vec::new(),
                function: None,
                panic: None,
            }),
        }
    }
}

/// `work` as the chunk of one loop's types that it is.
fn own<T: 'static, U: 'static, F: 'static>(work: Box<dyn Work>) -> Box<Chunk<T, U, F>> {
    let work: Box<dyn Any> = work;
    work.downcast()
        .expect("a loop takes only chunks of its own types, and holds the crew until all are back")
}

#[cfg(test)]
mod tests;
