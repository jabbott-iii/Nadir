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

//! Scoped timers: [`profile_scope!`](crate::profile_scope) records how long
//! a block ran, and [`take_frame`] collects the records of the thread that
//! calls it and of the workers of the job pools it started.
//!
//! Recording is behind the `profile` feature. With the feature off, which is
//! the default, `profile_scope!` expands to nothing and [`take_frame`]
//! yields no records, so call sites need no `cfg` of their own.

use std::time::{Duration, Instant};

/// The most records one thread keeps between calls to [`take_frame`].
/// Scopes that finish beyond this are dropped.
///
/// The limit bounds memory on threads that record scopes but never collect
/// them.
pub const MAX_RECORDS_PER_THREAD: usize = 65_536;

/// One finished scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopeRecord {
    /// The name given to `profile_scope!`.
    pub name: &'static str,
    /// When the scope was entered.
    pub start: Instant,
    /// How long the scope ran.
    pub duration: Duration,
    /// Nesting depth: 0 for a scope with no enclosing scope on its thread.
    pub depth: u32,
    /// The thread it ran on: 0 for the one that collected it
    /// ([`take_frame`]), or a worker of a [`JobPool`](crate::jobs::JobPool)
    /// that thread started. The first pool's worker `nadir-jobs-0` is 1, the
    /// next 2, and so on; another pool's workers take the numbers left.
    pub thread: u32,
}

/// Times the rest of the enclosing block under `name`, a `&'static str`.
///
/// ```
/// fn update_world() {
///     nadir_core::profile_scope!("update_world");
///     // ... everything to the end of the function is timed ...
/// }
/// # update_world();
/// ```
///
/// Without the `profile` feature of `nadir-core` this expands to nothing,
/// and `name` is not evaluated.
#[macro_export]
macro_rules! profile_scope {
    ($name:expr) => {
        $crate::__profile_scope!($name);
    };
}

#[doc(hidden)]
#[macro_export]
#[cfg(feature = "profile")]
macro_rules! __profile_scope {
    ($name:expr) => {
        let _profile_scope = $crate::profile::Scope::enter($name);
    };
}

#[doc(hidden)]
#[macro_export]
#[cfg(not(feature = "profile"))]
macro_rules! __profile_scope {
    ($name:expr) => {};
}

/// Moves the finished scopes of the calling thread, and of the workers of the
/// job pools it started ([`JobPool`](crate::jobs::JobPool)), into `out`,
/// replacing what it held.
///
/// Call this once per frame, and pass the same `Vec` each time: its
/// allocation is handed back to the recorder, so steady-state profiling does
/// not allocate.
///
/// The calling thread's records come first, then each worker's together, by
/// [`ScopeRecord::thread`]. Each thread's are in the order its scopes ended,
/// so a parent follows its children. A scope that is still open is not
/// included; it appears in the frame in which it ends.
///
/// Another thread's records, and those of the pools it started, are its own
/// to take. A pool's worker has none: the thread that started it takes them.
/// Those a worker left when its pool was dropped can be taken until
/// the thread starts another pool.
pub fn take_frame(out: &mut Vec<ScopeRecord>) {
    out.clear();
    #[cfg(feature = "profile")]
    recorder::take(out);
}

/// Where a pool's worker records its scopes, for the thread that starts the
/// pool to take. Without the `profile` feature it is nothing.
pub(crate) struct WorkerRecords {
    #[cfg(feature = "profile")]
    shared: std::sync::Arc<recorder::Shared>,
}

impl WorkerRecords {
    /// The records of a worker that the calling thread is about to start.
    pub(crate) fn new() -> Self {
        Self {
            #[cfg(feature = "profile")]
            shared: recorder::share(),
        }
    }

    /// Makes the calling thread, the worker, record its scopes here from now
    /// on.
    pub(crate) fn record_here(self) {
        #[cfg(feature = "profile")]
        recorder::record_into(self.shared);
    }
}

#[cfg(feature = "profile")]
pub use recorder::Scope;

#[cfg(feature = "profile")]
mod recorder {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::time::Instant;

    use super::{MAX_RECORDS_PER_THREAD, ScopeRecord};

    /// The records a worker has room for from the start. Which worker runs
    /// what differs from frame to frame, so a buffer that grew as needed
    /// could still grow long after the first frames.
    const WORKER_RECORDS: usize = 1_024;

    thread_local! {
        static RECORDS: RefCell<Vec<ScopeRecord>> = const { RefCell::new(Vec::new()) };
        /// The depth the next scope on this thread will have.
        static DEPTH: Cell<u32> = const { Cell::new(0) };
        /// On a pool's worker, where its records go in place of `RECORDS`.
        static SHARED: OnceCell<Arc<Shared>> = const { OnceCell::new() };
        /// The records of the workers this thread started, by their numbers.
        /// Those of a worker that has ended stay until another starts.
        static WORKERS: RefCell<Vec<Arc<Shared>>> = const { RefCell::new(Vec::new()) };
    }

    /// A worker's records, which it shares with the thread that takes them.
    pub(super) struct Shared {
        /// [`ScopeRecord::thread`].
        thread: u32,
        records: Mutex<Vec<ScopeRecord>>,
    }

    impl Shared {
        /// Whether its worker is about to start or has not ended: the worker
        /// holds the other reference.
        fn is_in_use(self: &Arc<Self>) -> bool {
            Arc::strong_count(self) > 1
        }

        fn lock(&self) -> MutexGuard<'_, Vec<ScopeRecord>> {
            // Nothing panics while holding it, but poisoned records are still
            // records.
            self.records.lock().unwrap_or_else(PoisonError::into_inner)
        }
    }

    /// Makes a place for the records of a worker that this thread starts.
    pub(super) fn share() -> Arc<Shared> {
        WORKERS.with_borrow_mut(|workers| {
            workers.retain(Shared::is_in_use);
            // The first number that no worker has is one more than its place,
            // as they are in order.
            let place = (0..)
                .zip(workers.iter())
                .take_while(|&(place, worker)| worker.thread == place + 1)
                .count();
            let shared = Arc::new(Shared {
                thread: place as u32 + 1,
                records: Mutex::new(Vec::new()),
            });
            workers.insert(place, Arc::clone(&shared));
            shared
        })
    }

    /// Makes this thread record into `shared`.
    pub(super) fn record_into(shared: Arc<Shared>) {
        shared.lock().reserve(WORKER_RECORDS);
        // Set once, as the thread starts.
        let _ = SHARED.with(|own| own.set(shared));
    }

    /// The guard behind `profile_scope!`. It records itself when dropped.
    #[doc(hidden)]
    pub struct Scope {
        name: &'static str,
        start: Instant,
        depth: u32,
    }

    impl Scope {
        /// Starts timing. Use `profile_scope!` instead of calling this.
        pub fn enter(name: &'static str) -> Self {
            // The thread-local is gone only while the thread is shutting
            // down; a scope entered then is simply recorded at depth 0.
            let depth = DEPTH
                .try_with(|depth| depth.replace(depth.get() + 1))
                .unwrap_or(0);
            Self {
                name,
                start: Instant::now(),
                depth,
            }
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            let mut record = ScopeRecord {
                name: self.name,
                start: self.start,
                duration: self.start.elapsed(),
                depth: self.depth,
                thread: 0,
            };
            // These accesses fail only while the thread is shutting down,
            // when there is nobody left to read the record.
            let _ = DEPTH.try_with(|depth| depth.set(self.depth));
            let _ = SHARED.try_with(|shared| match shared.get() {
                Some(shared) => {
                    record.thread = shared.thread;
                    keep(&mut shared.lock(), record);
                }
                None => {
                    let _ = RECORDS.try_with(|records| {
                        if let Ok(mut records) = records.try_borrow_mut() {
                            keep(&mut records, record);
                        }
                    });
                }
            });
        }
    }

    fn keep(records: &mut Vec<ScopeRecord>, record: ScopeRecord) {
        if records.len() < MAX_RECORDS_PER_THREAD {
            records.push(record);
        }
    }

    /// Swaps the thread's records with the (empty) `out`, and moves its
    /// workers' after them.
    pub(super) fn take(out: &mut Vec<ScopeRecord>) {
        // Both accesses fail only while the thread is shutting down; `out`
        // then stays as it is.
        let _ = RECORDS.try_with(|records| {
            if let Ok(mut records) = records.try_borrow_mut() {
                std::mem::swap(&mut *records, out);
            }
        });
        let _ = WORKERS.try_with(|workers| {
            for worker in workers.borrow().iter() {
                // Copied, so that the worker's buffer keeps its room.
                out.append(&mut worker.lock());
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "profile"))]
    mod disabled {
        use super::super::*;
        use std::cell::Cell;

        #[test]
        fn without_the_feature_nothing_is_recorded_or_evaluated() {
            let evaluated = Cell::new(false);
            {
                crate::profile_scope!("outer");
                crate::profile_scope!({
                    evaluated.set(true);
                    "inner"
                });
            }
            assert!(!evaluated.get(), "profile_scope! evaluated its argument");

            let stale = ScopeRecord {
                name: "stale",
                start: Instant::now(),
                duration: Duration::ZERO,
                depth: 0,
                thread: 0,
            };
            let mut frame = vec![stale];
            take_frame(&mut frame);
            assert!(frame.is_empty());
        }
    }

    #[cfg(feature = "profile")]
    mod recording {
        use super::super::*;
        use std::sync::{Arc, Barrier};
        use std::thread;

        use crate::jobs::JobPool;

        fn names(frame: &[ScopeRecord]) -> Vec<(&'static str, u32)> {
            frame
                .iter()
                .map(|record| (record.name, record.depth))
                .collect()
        }

        /// The threads of `frame`'s records, each as often as it has some.
        fn threads(frame: &[ScopeRecord]) -> Vec<u32> {
            frame.iter().map(|record| record.thread).collect()
        }

        /// Has every worker of `pool` record a scope `name`, once each.
        fn record_on_each_worker(pool: &JobPool, name: &'static str) {
            // A worker waits here once it has recorded, so none does it twice.
            let recorded = Arc::new(Barrier::new(pool.workers() + 1));
            let work: Arc<dyn Fn() + Send + Sync> = Arc::new({
                let recorded = Arc::clone(&recorded);
                move || {
                    {
                        crate::profile_scope!(name);
                    }
                    recorded.wait();
                }
            });
            pool.background().invite(&work, pool.workers());
            recorded.wait();
        }

        // Each test runs on its own thread, so each has its own records.

        #[test]
        fn scopes_last_to_the_end_of_their_block_and_nest() {
            let mut frame = Vec::new();
            {
                crate::profile_scope!("frame");
                {
                    crate::profile_scope!("update");
                    crate::profile_scope!("physics");
                    thread::sleep(Duration::from_millis(2));
                }
                crate::profile_scope!("render");
            }
            take_frame(&mut frame);
            // In the order they ended; depth counts enclosing scopes.
            assert_eq!(
                names(&frame),
                [("physics", 2), ("update", 1), ("render", 1), ("frame", 0)]
            );

            let [physics, update, render, whole] = frame[..] else {
                panic!("expected four records");
            };
            assert!(physics.duration >= Duration::from_millis(2));
            assert!(update.duration >= physics.duration);
            assert!(whole.duration >= update.duration);
            assert!(whole.start <= update.start && update.start <= physics.start);
            assert!(render.start >= update.start + update.duration);
            assert!(whole.start + whole.duration >= render.start + render.duration);
        }

        #[test]
        fn take_frame_empties_the_recorder_and_replaces_the_output() {
            let mut frame = Vec::new();
            {
                crate::profile_scope!("first");
            }
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("first", 0)]);

            // The old contents of `frame` are replaced, not appended to.
            {
                crate::profile_scope!("second");
            }
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("second", 0)]);

            take_frame(&mut frame);
            assert!(frame.is_empty());
        }

        #[test]
        fn steady_state_collection_reuses_both_buffers() {
            let mut frame = Vec::new();
            let mut pointers = Vec::new();
            for _ in 0..6 {
                for _ in 0..10 {
                    crate::profile_scope!("work");
                }
                take_frame(&mut frame);
                assert_eq!(frame.len(), 10);
                pointers.push((frame.as_ptr(), frame.capacity()));
            }
            // After warm-up the same two allocations alternate.
            assert_eq!(pointers[2], pointers[4]);
            assert_eq!(pointers[3], pointers[5]);
        }

        #[test]
        fn a_scope_open_across_take_frame_lands_in_the_next_frame() {
            let mut frame = Vec::new();
            {
                crate::profile_scope!("long");
                {
                    crate::profile_scope!("short");
                }
                take_frame(&mut frame);
                assert_eq!(names(&frame), [("short", 1)]);
            }
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("long", 0)]);
        }

        #[test]
        fn threads_record_separately() {
            let mut frame = Vec::new();
            {
                crate::profile_scope!("main");
            }
            let other = thread::spawn(|| {
                let mut frame = Vec::new();
                {
                    crate::profile_scope!("worker");
                }
                take_frame(&mut frame);
                names(&frame)
            })
            .join()
            .expect("worker thread panicked");
            assert_eq!(other, [("worker", 0)]);
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("main", 0)]);
        }

        #[test]
        fn the_workers_records_come_after_those_of_the_thread_that_started_them() {
            let pool = JobPool::new(3);
            let mut frame = Vec::new();
            for _ in 0..2 {
                record_on_each_worker(&pool, "work");
                {
                    crate::profile_scope!("main");
                }
                take_frame(&mut frame);
                assert_eq!(
                    names(&frame),
                    [("main", 0), ("work", 0), ("work", 0), ("work", 0)]
                );
                assert_eq!(threads(&frame), [0, 1, 2, 3]);
            }
            take_frame(&mut frame);
            assert!(frame.is_empty());

            // Another thread may use the pool, but does not take its records.
            thread::scope(|scope| {
                let other = scope.spawn(|| {
                    record_on_each_worker(&pool, "for another");
                    let mut frame = Vec::new();
                    take_frame(&mut frame);
                    frame.len()
                });
                assert_eq!(other.join().expect("no panic"), 0);
            });
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("for another", 0); 3]);
        }

        #[test]
        fn a_workers_scopes_nest_on_their_own() {
            let pool = JobPool::new(1);
            crate::profile_scope!("open here");
            let done = Arc::new(Barrier::new(2));
            let work: Arc<dyn Fn() + Send + Sync> = Arc::new({
                let done = Arc::clone(&done);
                move || {
                    {
                        crate::profile_scope!("outer");
                        crate::profile_scope!("inner");
                    }
                    done.wait();
                }
            });
            pool.background().invite(&work, 1);
            done.wait();
            let mut frame = Vec::new();
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("inner", 1), ("outer", 0)]);
            assert_eq!(threads(&frame), [1, 1]);
        }

        #[test]
        fn the_workers_of_each_pool_get_the_lowest_numbers_left() {
            let mut frame = Vec::new();
            let mut numbers = |pool: &JobPool| {
                record_on_each_worker(pool, "work");
                take_frame(&mut frame);
                threads(&frame)
            };
            let first = JobPool::new(2);
            let second = JobPool::new(1);
            assert_eq!(numbers(&first), [1, 2]);
            assert_eq!(numbers(&second), [3]);
            drop(first);
            let third = JobPool::new(3);
            assert_eq!(numbers(&third), [1, 2, 4]);
            assert_eq!(numbers(&second), [3]);
        }

        #[test]
        fn what_a_dropped_pools_workers_recorded_is_taken_once() {
            let mut frame = Vec::new();
            let pool = JobPool::new(2);
            record_on_each_worker(&pool, "last words");
            drop(pool);
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("last words", 0); 2]);
            take_frame(&mut frame);
            assert!(frame.is_empty());

            // Not taken before the next pool starts, they are gone.
            let pool = JobPool::new(1);
            record_on_each_worker(&pool, "lost");
            drop(pool);
            let _pool = JobPool::new(1);
            take_frame(&mut frame);
            assert!(frame.is_empty());
        }

        #[test]
        fn a_workers_records_beyond_the_limit_are_dropped() {
            let pool = JobPool::new(1);
            for _ in 0..MAX_RECORDS_PER_THREAD / 1_024 {
                record_on_each_worker(&pool, "flood");
            }
            let flood: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {
                for _ in 0..MAX_RECORDS_PER_THREAD {
                    crate::profile_scope!("flood");
                }
            });
            pool.background().invite(&flood, 1);
            // Taken up after the flood, as invitations wait in order.
            record_on_each_worker(&pool, "after");
            let mut frame = Vec::new();
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("flood", 0); MAX_RECORDS_PER_THREAD]);
            // Recording resumes once the records are collected.
            record_on_each_worker(&pool, "after");
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("after", 0)]);
        }

        #[test]
        fn records_beyond_the_limit_are_dropped() {
            let mut frame = Vec::new();
            for _ in 0..MAX_RECORDS_PER_THREAD + 100 {
                crate::profile_scope!("flood");
            }
            take_frame(&mut frame);
            assert_eq!(frame.len(), MAX_RECORDS_PER_THREAD);
            // Recording resumes once the records are collected.
            {
                crate::profile_scope!("after");
            }
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("after", 0)]);
        }

        #[test]
        fn the_name_can_be_any_static_str_expression() {
            struct System {
                name: &'static str,
            }
            let system = System {
                name: "player_move",
            };
            let mut frame = Vec::new();
            {
                crate::profile_scope!(system.name);
            }
            take_frame(&mut frame);
            assert_eq!(names(&frame), [("player_move", 0)]);
        }
    }
}
