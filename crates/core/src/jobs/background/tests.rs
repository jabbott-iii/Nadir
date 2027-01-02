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

use std::sync::atomic::AtomicUsize;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use super::super::JobPool;
use super::*;

/// The longest any test waits for a thread. A test that gets there fails.
const PATIENCE: Duration = Duration::from_secs(30);

/// The message of the panic that `run` ends in.
fn panic_of(run: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(run)).expect_err("it panics");
    message(payload.as_ref()).to_string()
}

/// A job that a worker has begun, and that runs until [`Gate::open`].
struct Gate {
    /// Gives whether the gate opened within [`PATIENCE`].
    job: BackgroundJob<bool>,
    opener: Sender<()>,
}

/// A job that waits for its gate, not begun yet perhaps, and what it sends
/// once it is.
fn gate(background: &Background) -> (Gate, Receiver<ThreadId>) {
    let (opener, opened) = channel();
    let (began, begun) = channel();
    let job = background.spawn("gate", move || {
        began.send(thread::current().id()).unwrap();
        opened.recv_timeout(PATIENCE).is_ok()
    });
    (Gate { job, opener }, begun)
}

impl Gate {
    /// Starts one, and waits until a worker has begun it.
    fn shut(background: &Background) -> Self {
        let (gate, begun) = gate(background);
        begun.recv_timeout(PATIENCE).expect("a worker begins it");
        gate
    }

    /// Lets the job end, and checks that it waited for this.
    fn open(self) {
        self.opener.send(()).expect("the job waits for it");
        assert!(self.job.wait(), "the gate was not opened in time");
    }
}

/// Waits until no worker of `background` is busy.
fn idle(background: &Background) {
    let start = Instant::now();
    let backlog = &background.backlog;
    while (0..backlog.busy.len()).any(|worker| backlog.is_busy(worker)) {
        assert!(start.elapsed() < PATIENCE, "a worker is still busy");
        thread::sleep(Duration::from_millis(1));
    }
}

/// How many jobs wait for a worker.
fn waiting(background: &Background) -> usize {
    background.backlog.lock().jobs.len()
}

/// How many could wait before their list grows.
fn room(background: &Background) -> usize {
    background.backlog.lock().jobs.capacity()
}

#[test]
fn a_job_gives_its_result_with_any_number_of_workers() {
    for workers in [0, 1, 2, 7] {
        let pool = JobPool::new(workers);
        let background = pool.background();
        let jobs: Vec<_> = (0..200_u64)
            .map(|n| background.spawn("square", move || n * n))
            .collect();
        let squares: Vec<u64> = jobs.into_iter().map(BackgroundJob::wait).collect();
        let expected: Vec<u64> = (0..200).map(|n| n * n).collect();
        assert_eq!(squares, expected, "{workers} workers");
        assert_eq!(waiting(&background), 0, "{workers} workers");
    }
}

#[test]
fn a_worker_runs_a_job_while_its_caller_goes_on() {
    let pool = JobPool::new(1);
    let (gate, begun) = gate(&pool.background());
    // It has begun, on another thread, though no one waits for it.
    let ran_on = begun.recv_timeout(PATIENCE).expect("a worker begins it");
    assert_ne!(ran_on, thread::current().id());
    gate.open();
}

#[test]
fn waiting_for_a_running_job_waits_for_its_end() {
    let pool = JobPool::new(1);
    let gate = Gate::shut(&pool.background());
    let opener = gate.opener.clone();
    let late = Duration::from_millis(50);
    let start = Instant::now();
    let helper = thread::spawn(move || {
        thread::sleep(late);
        opener.send(()).unwrap();
    });
    assert!(gate.job.wait());
    assert!(start.elapsed() >= late);
    helper.join().unwrap();
}

#[test]
fn with_no_workers_a_job_runs_on_the_thread_that_waits_for_it() {
    let background = JobPool::new(0).background();
    let ran = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&ran);
    let job = background.spawn("who", move || {
        counter.fetch_add(1, Ordering::SeqCst);
        thread::current().id()
    });
    assert_eq!(waiting(&background), 0, "nothing is kept for no worker");
    assert_eq!(ran.load(Ordering::SeqCst), 0);
    assert_eq!(job.wait(), thread::current().id());
    assert_eq!(ran.load(Ordering::SeqCst), 1);
}

#[test]
fn a_job_no_worker_has_begun_runs_on_the_thread_that_waits_for_it() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let job = background.spawn("who", || thread::current().id());
    let other = background.spawn("other", || 7);
    assert_eq!(waiting(&background), 2);
    assert_eq!(job.wait(), thread::current().id());
    assert_eq!(waiting(&background), 1, "only its own is gone");
    gate.open();
    assert_eq!(other.wait(), 7);
}

#[test]
fn jobs_begin_in_the_order_they_were_started() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let (began, begun) = channel();
    let jobs: Vec<_> = (0..20)
        .map(|n| {
            let began = began.clone();
            background.spawn("note", move || began.send(n).unwrap())
        })
        .collect();
    gate.open();
    // Read as they begin, not waited for, so that the worker runs them all.
    let order: Vec<i32> = (0..20)
        .map(|_| begun.recv_timeout(PATIENCE).unwrap())
        .collect();
    assert_eq!(order, (0..20).collect::<Vec<i32>>());
    jobs.into_iter().for_each(BackgroundJob::wait);
}

#[test]
fn every_worker_takes_jobs_and_takes_more_once_it_is_free() {
    let pool = JobPool::new(3);
    let background = pool.background();
    for round in 0..3 {
        // Three jobs that wait for each other's gates have a worker each.
        let gates: Vec<_> = (0..3).map(|_| Gate::shut(&background)).collect();
        let busy: Vec<bool> = (0..3).map(|n| background.backlog.is_busy(n)).collect();
        assert_eq!(busy, [true; 3], "round {round}");
        gates.into_iter().for_each(Gate::open);
        idle(&background);
    }
}

#[test]
fn a_job_given_up_before_it_begins_never_runs() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let ran = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&ran);
    let job = background.spawn("never", move || counter.fetch_add(1, Ordering::SeqCst));
    assert_eq!(Arc::strong_count(&ran), 2);
    drop(job);
    // What it held is let go at once.
    assert_eq!(Arc::strong_count(&ran), 1);
    assert_eq!(waiting(&background), 0);
    gate.open();
    idle(&background);
    assert_eq!(ran.load(Ordering::SeqCst), 0);
}

/// Panics as it is dropped, once it has said so.
struct Sour(Sender<()>);

impl Drop for Sour {
    fn drop(&mut self) {
        self.0.send(()).unwrap();
        panic!("sour");
    }
}

#[test]
fn the_result_of_a_job_given_up_as_it_runs_is_dropped_and_the_worker_goes_on() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let (opener, opened) = channel::<()>();
    let (began, begun) = channel();
    let (dropped, drops) = channel();
    let job = background.spawn("sour", move || {
        began.send(()).unwrap();
        opened.recv_timeout(PATIENCE).unwrap();
        Sour(dropped)
    });
    begun.recv_timeout(PATIENCE).expect("a worker begins it");
    drop(job);
    opener.send(()).unwrap();
    drops.recv_timeout(PATIENCE).expect("the result is dropped");
    // The worker outlives the panic: it begins another.
    Gate::shut(&background).open();
}

#[test]
fn a_panic_reaches_the_thread_that_waits_with_the_name_of_the_job() {
    for workers in [0, 1] {
        let pool = JobPool::new(workers);
        let background = pool.background();
        let job = background.spawn("divide", || -> u32 { panic!("by {}", 0) });
        // Without this, the calling thread may run it in the worker's place.
        idle(&background);
        assert_eq!(
            panic_of(|| {
                job.wait();
            }),
            "background job `divide` panicked: by 0",
            "{workers} workers"
        );
        assert_eq!(background.spawn("next", || 5).wait(), 5);
    }
}

#[test]
fn a_loop_leaves_out_a_worker_that_runs_a_background_job() {
    let pool = JobPool::new(2);
    let background = pool.background();
    let caller = thread::current().id();
    let who = |pool: &JobPool| {
        let mut ran_on = vec![None; 640];
        pool.map_chunks("who", &[(); 640], &mut ran_on, |()| {
            // Long enough for a free worker to take a chunk.
            thread::sleep(Duration::from_micros(20));
            Some(thread::current().id())
        });
        let mut others: Vec<ThreadId> = Vec::new();
        for id in ran_on.into_iter().flatten() {
            if id != caller && !others.contains(&id) {
                others.push(id);
            }
        }
        others.len()
    };
    assert_eq!(who(&pool), 2);
    let one = Gate::shut(&background);
    assert_eq!(who(&pool), 1);
    let two = Gate::shut(&background);
    // Neither gate has opened, so a loop that gave a busy worker a chunk
    // would wait here until the gate gave up, and `open` would say so.
    assert_eq!(who(&pool), 0);
    one.open();
    two.open();
    idle(&background);
    assert_eq!(who(&pool), 2);
}

#[test]
fn a_worker_that_a_job_takes_in_the_middle_of_a_loop_gets_no_more_chunks() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let caller = thread::current().id();
    let (opener, opened) = channel::<()>();
    let opened = Arc::new(Mutex::new(opened));
    let job = Arc::new(Mutex::new(None));
    let mut output = vec![0; 64];
    let (inner, held) = (background.clone(), Arc::clone(&job));
    pool.map_chunks("busy", &[1; 64], &mut output, move |&n| {
        if thread::current().id() == caller {
            let mut held = held.lock().unwrap();
            if held.is_none() {
                // The worker has its chunks. It turns to this one after them.
                let opened = Arc::clone(&opened);
                *held = Some(inner.spawn("gate", move || {
                    opened.lock().unwrap().recv_timeout(PATIENCE).is_ok()
                }));
            }
            // Slow, so that the worker hands its chunks back while the caller
            // has more it could give.
            thread::sleep(Duration::from_micros(200));
        }
        n + 1
    });
    assert_eq!(output, [2; 64]);
    opener.send(()).unwrap();
    let job = job.lock().unwrap().take().expect("the caller ran a chunk");
    assert!(job.wait(), "the loop waited for the job");
}

#[test]
fn a_loop_in_a_background_job_shares_with_the_other_workers() {
    let pool = Arc::new(JobPool::new(2));
    let inner = Arc::clone(&pool);
    let job = pool.background().spawn("outer", move || {
        let mut output = vec![0_u32; 5_000];
        let input: Vec<u32> = (0..5_000).collect();
        inner.map_chunks("double", &input, &mut output, |&n| n * 2);
        output
    });
    let doubled: Vec<u32> = (0..5_000).map(|n| n * 2).collect();
    assert_eq!(job.wait(), doubled);
}

#[test]
fn a_dropped_pool_ends_the_job_that_runs_and_leaves_the_others_to_their_handles() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let waits = background.spawn("waits", || thread::current().id());
    let (opener, backlog) = (gate.opener.clone(), Arc::clone(&background.backlog));
    let helper = thread::spawn(move || {
        // Once the pool has begun to drop, and waits for the gate's job.
        let start = Instant::now();
        while !backlog.lock().workers.is_empty() {
            assert!(start.elapsed() < PATIENCE, "the pool does not drop");
            thread::sleep(Duration::from_millis(1));
        }
        opener.send(()).unwrap();
    });
    drop(pool);
    helper.join().unwrap();
    assert!(matches!(*gate.job.slot.lock(), State::Done(Ok(true))));
    // The worker left it as it ended, so it has only this thread, as one
    // started now has.
    assert_eq!(waits.wait(), thread::current().id());
    let late = background.spawn("late", || thread::current().id());
    assert_eq!(late.wait(), thread::current().id());
}

#[test]
fn handles_can_go_to_other_threads_and_show_what_they_are() {
    fn shared<T: Send + Sync>() {}
    shared::<Background>();
    // A result need not be `Sync`, as one thread at a time has it.
    shared::<BackgroundJob<std::cell::Cell<u8>>>();
    let background = JobPool::new(0).background();
    assert_eq!(format!("{background:?}"), "Background { waiting: 0, .. }");
    let job = background.spawn("shown", || ());
    assert_eq!(format!("{job:?}"), "BackgroundJob { name: \"shown\", .. }");
}

/// Work that tells each call's thread, then runs until it is let go.
fn held_work() -> (Arc<dyn Fn() + Send + Sync>, Receiver<ThreadId>, Sender<()>) {
    let (began, begun) = channel();
    let (let_go, held) = channel::<()>();
    let held = Mutex::new(held);
    let work = Arc::new(move || {
        began.send(thread::current().id()).unwrap();
        // Ends when the test sends, or lets its sender go.
        let _ = held.lock().unwrap().recv_timeout(PATIENCE);
    });
    (work, begun, let_go)
}

#[test]
fn the_work_is_called_once_for_each_invited_worker() {
    let pool = JobPool::new(4);
    let background = pool.background();
    let (work, begun, let_go) = held_work();
    assert_eq!(background.invite(&work, 3), 3);
    let threads: Vec<_> = (0..3)
        .map(|_| begun.recv_timeout(PATIENCE).expect("a worker comes"))
        .collect();
    for (index, thread) in threads.iter().enumerate() {
        assert_ne!(*thread, thread::current().id());
        assert!(!threads[..index].contains(thread), "one worker came twice");
    }
    drop(let_go);
    idle(&background);
    assert!(begun.try_recv().is_err(), "a fourth call was made");
}

#[test]
fn only_free_workers_are_invited() {
    let pool = JobPool::new(3);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let (work, begun, let_go) = held_work();
    assert_eq!(background.invite(&work, 1), 1);
    assert_eq!(background.invite(&work, 63), 1, "one is left");
    assert_eq!(background.invite(&work, 63), 0, "none is left");
    drop(let_go);
    for _ in 0..2 {
        begun.recv_timeout(PATIENCE).expect("a worker comes");
    }
    gate.open();
    idle(&background);
    assert_eq!(background.invite(&work, 0), 0);
    assert_eq!(background.invite(&work, 63), 3, "all are free again");
    idle(&background);
}

#[test]
fn an_invitation_waits_for_a_worker_that_is_about_to_be_free() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let (work, begun, let_go) = held_work();
    assert_eq!(background.invite(&work, 1), 1);
    begun.recv_timeout(PATIENCE).expect("the worker comes");
    // The work's end shows before its worker counts as free, so whoever sees
    // the end may invite again while no worker is free.
    assert_eq!(background.invite(&work, 1), 0, "none is free");
    drop(let_go);
    begun
        .recv_timeout(PATIENCE)
        .expect("the worker comes again");
}

#[test]
fn invitations_that_wait_do_not_pile_up() {
    let pool = JobPool::new(2);
    let background = pool.background();
    let gates = [Gate::shut(&background), Gate::shut(&background)];
    let (work, begun, let_go) = held_work();
    drop(let_go);
    for _ in 0..100 {
        assert_eq!(background.invite(&work, 63), 0);
    }
    assert_eq!(waiting(&background), 2, "one for each worker");
    gates.into_iter().for_each(Gate::open);
    idle(&background);
    assert_eq!(begun.try_iter().count(), 2);
}

#[test]
fn invitations_to_one_work_leave_room_for_those_to_another() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let gate = Gate::shut(&background);
    let (one, one_begun, let_one_go) = held_work();
    let (other, other_begun, let_other_go) = held_work();
    drop((let_one_go, let_other_go));
    assert_eq!(background.invite(&one, 1), 0);
    assert_eq!(background.invite(&other, 1), 0);
    gate.open();
    idle(&background);
    assert_eq!(one_begun.try_iter().count(), 1);
    assert_eq!(other_begun.try_iter().count(), 1);
}

#[test]
fn two_works_can_invite_every_worker_while_none_is_free_before_the_list_grows() {
    for workers in [1, 4, 7] {
        let pool = JobPool::new(workers);
        let background = pool.background();
        let at_first = room(&background);
        let gates: Vec<_> = (0..workers).map(|_| Gate::shut(&background)).collect();
        // As an app's ticks do, and then its frames.
        for waits in [workers, 2 * workers] {
            let work: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
            assert_eq!(background.invite(&work, 63), 0, "{workers} workers");
            assert_eq!(waiting(&background), waits, "{workers} workers");
        }
        assert_eq!(room(&background), at_first, "{workers} workers");
        gates.into_iter().for_each(Gate::open);
    }
}

#[test]
fn a_pool_of_no_workers_or_one_dropped_invites_nobody() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let work: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
        counted.fetch_add(1, Ordering::Relaxed);
    });
    let background = JobPool::new(0).background();
    assert_eq!(background.invite(&work, 5), 0);
    let pool = JobPool::new(2);
    let background = pool.background();
    drop(pool);
    assert_eq!(background.invite(&work, 5), 0);
    assert_eq!(waiting(&background), 0);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    // Nothing of the pool's still holds the work.
    drop(work);
    assert_eq!(Arc::strong_count(&calls), 1);
}

#[test]
fn a_loop_leaves_out_a_worker_that_shares_in_other_work() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let (work, begun, let_go) = held_work();
    assert_eq!(background.invite(&work, 1), 1);
    begun.recv_timeout(PATIENCE).expect("the worker comes");
    // The loop would wait for the worker's chunks, and so for `let_go`.
    let start = Instant::now();
    let input: Vec<u32> = (0..1000).collect();
    let mut threads = vec![None; input.len()];
    pool.map_chunks("ids", &input, &mut threads, |_| {
        Some(thread::current().id())
    });
    assert!(threads.iter().all(|&id| id == Some(thread::current().id())));
    assert!(start.elapsed() < PATIENCE, "the loop waited for the worker");
    drop(let_go);
    idle(&background);
}

#[test]
fn work_that_panics_leaves_its_worker_to_the_next() {
    let pool = JobPool::new(1);
    let background = pool.background();
    let work: Arc<dyn Fn() + Send + Sync> = Arc::new(|| panic!("a piece fails"));
    assert_eq!(background.invite(&work, 1), 1);
    idle(&background);
    let job = background.spawn("next", || thread::current().id());
    let gate = Gate::shut(&background);
    assert_ne!(job.wait(), thread::current().id(), "the worker is gone");
    gate.open();
}
