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

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar};
use std::thread::ThreadId;
use std::time::Duration;

use super::*;
use crate::Pcg32;
use crate::testing::check;

/// The numbers of workers that every result is compared across.
const WORKERS: [usize; 4] = [0, 1, 2, 7];

/// Some numbers that a chain of roundings follows, so that a result computed
/// in another order would differ in its last bits.
fn numbers(len: usize) -> Vec<f32> {
    (0..len).map(|i| (i as f32).mul_add(0.37, 1.1)).collect()
}

fn rounded(number: &f32) -> f32 {
    (0..20).fold(*number, |sum, step| (sum * 1.01 + step as f32).sqrt())
}

/// The bits of each number: equal only if the numbers are, `-0.0` and NaN
/// included.
fn bits(numbers: &[f32]) -> Vec<u32> {
    numbers.iter().map(|number| number.to_bits()).collect()
}

/// The message of the panic that `run` ends in.
fn panic_of(run: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(run)).expect_err("it panics");
    message(payload.as_ref()).to_string()
}

#[test]
fn a_loop_gives_the_same_bits_with_any_number_of_workers() {
    let pools = WORKERS.map(JobPool::new);
    for len in [0, 1, 2, 3, 63, 64, 65, 127, 128, 129, 1_000, 5_000] {
        let input = numbers(len);
        let expected: Vec<f32> = input.iter().map(rounded).collect();
        for pool in &pools {
            let mut output = vec![f32::NAN; len];
            pool.map_chunks("round", &input, &mut output, rounded);
            assert_eq!(bits(&output), bits(&expected), "{pool:?}, {len} elements");
        }
    }
}

#[test]
fn random_loops_give_what_a_plain_loop_gives() {
    let pools = WORKERS.map(JobPool::new);
    let generate = |rng: &mut Pcg32| {
        let input: Vec<u32> = (0..rng.range(0..400_u32)).map(|_| rng.next_u32()).collect();
        (rng.next_u32(), input)
    };
    check("map_chunks", 200, generate, |(key, input)| {
        let key = *key;
        let mix = move |&n: &u32| u64::from(n ^ key) * 3;
        let expected: Vec<u64> = input.iter().map(mix).collect();
        for pool in &pools {
            let mut output = vec![0; input.len()];
            pool.map_chunks("mix", input, &mut output, mix);
            if output != expected {
                return Err(format!("{pool:?} gave {output:?}"));
            }
        }
        Ok(())
    });
}

#[test]
fn an_input_is_split_into_at_most_64_chunks_by_its_length_alone() {
    let lens = [0, 1, 63, 64, 65, 128, 129, 5_000, usize::MAX];
    let expected = [0, 1, 1, 1, 2, 2, 3, 79, usize::MAX / 64 + 1];
    assert_eq!(lens.map(chunk_len), expected);

    // A function that counts its calls shows where each clone of it starts:
    // the same places with any number of workers.
    let input = vec![(); 5_000];
    let expected: Vec<usize> = (0..5_000).map(|place| place % 79).collect();
    for workers in WORKERS {
        let calls = Cell::new(0);
        let mut output = vec![usize::MAX; input.len()];
        JobPool::new(workers).map_chunks("count", &input, &mut output, move |()| {
            calls.replace(calls.get() + 1)
        });
        assert_eq!(output, expected, "{workers} workers");
    }
}

#[test]
fn the_workers_and_the_calling_thread_run_chunks_at_the_same_time() {
    let pool = JobPool::new(3);
    // Each element waits up to 30 s for four threads to have come, so all
    // of them meet only if they run chunks at the same time.
    let met = Arc::new((Mutex::new(BTreeSet::new()), Condvar::new()));
    let mut output = vec![false; 64];
    pool.map_chunks("meet", &[(); 64], &mut output, move |()| {
        let (names, changed) = &*met;
        let mut names = names.lock().unwrap();
        names.insert(format!("{:?}", thread::current().id()));
        changed.notify_all();
        let (names, _) = changed
            .wait_timeout_while(names, Duration::from_secs(30), |names| names.len() < 4)
            .unwrap();
        names.len() == 4
    });
    assert!(output.iter().all(|&met| met), "{output:?}");
}

#[test]
fn each_worker_gets_a_chunk_and_the_calling_thread_the_last() {
    let caller = thread::current().id();
    for workers in [1, 3] {
        let len = workers + 1;
        let mut ran_on = vec![caller; len];
        JobPool::new(workers).map_chunks("who", &vec![(); len], &mut ran_on, |()| {
            thread::current().id()
        });
        assert_eq!(ran_on[workers], caller, "{workers} workers");
        let others: Vec<ThreadId> = ran_on[..workers].to_vec();
        for (index, id) in others.iter().enumerate() {
            assert_ne!(*id, caller, "{workers} workers");
            assert!(
                !others[..index].contains(id),
                "{workers} workers: {others:?}"
            );
        }
    }
}

#[test]
fn with_no_workers_every_element_runs_on_the_calling_thread() {
    let pool = JobPool::new(0);
    let mut ran_on = [None; 200];
    pool.map_chunks("who", &[(); 200], &mut ran_on, |()| {
        Some(thread::current().id())
    });
    assert_eq!(ran_on, [Some(thread::current().id()); 200]);
}

#[test]
fn a_pool_starts_the_workers_asked_for_up_to_63() {
    assert_eq!(JobPool::new(0).workers(), 0);
    assert_eq!(JobPool::new(3).workers(), 3);
    assert_eq!(JobPool::new(63).workers(), 63);
    assert_eq!(JobPool::new(64).workers(), 63);
    assert_eq!(JobPool::new(usize::MAX).workers(), 63);
}

#[test]
fn a_pool_goes_on_with_the_workers_that_could_start() {
    for started in [0, 2] {
        let mut asked = 0;
        let pool = JobPool::start(5, |thread, body| {
            asked += 1;
            if asked > started {
                return Err(io::Error::other("no more threads"));
            }
            thread.spawn(body)
        });
        assert_eq!(asked, started + 1);
        assert_eq!(pool.workers(), started);
        let input = numbers(1_000);
        let mut output = vec![0.0; 1_000];
        pool.map_chunks("round", &input, &mut output, rounded);
        let expected: Vec<f32> = input.iter().map(rounded).collect();
        assert_eq!(bits(&output), bits(&expected));
    }
}

#[test]
fn what_the_function_holds_is_let_go_before_the_call_returns() {
    for workers in WORKERS {
        let pool = JobPool::new(workers);
        for panics in [false, true] {
            let shared = Arc::new(5_u32);
            let held = Arc::clone(&shared);
            let mut output = [0; 500];
            let input: Vec<u32> = (0..500).collect();
            let ran = catch_unwind(AssertUnwindSafe(|| {
                pool.map_chunks("add", &input, &mut output, move |&n| {
                    assert!(!panics || n != 250, "a bad element");
                    n + *held
                });
            }));
            assert_eq!(ran.is_err(), panics);
            assert_eq!(Arc::strong_count(&shared), 1, "{workers} workers");
        }
    }
}

#[test]
fn a_panic_names_the_job_and_the_first_element_that_panicked() {
    let input: Vec<u32> = (0..5_000).collect();
    for workers in WORKERS {
        let pool = JobPool::new(workers);
        for _ in 0..5 {
            let mut output = vec![0; input.len()];
            let text = panic_of(|| {
                pool.map_chunks("sum", &input, &mut output, |&n| {
                    // The first panic, in the third chunk, comes last in
                    // time wherever another thread runs a chunk after it.
                    if n == 200 {
                        thread::sleep(Duration::from_millis(10));
                    }
                    assert!(
                        ![200, 201, 300, 400, 900].contains(&n),
                        "element {n} is bad"
                    );
                    n
                });
            });
            assert_eq!(
                text, "job `sum` panicked: element 200 is bad",
                "{workers} workers"
            );
            // The chunks before it are done.
            assert_eq!(output[..158], input[..158], "{workers} workers");

            // The pool still works, and none of that loop's chunks is left
            // to be taken for one of the next's.
            pool.map_chunks("sum", &input, &mut output, |&n| n + 1);
            let expected: Vec<u32> = (1..=5_000).collect();
            assert_eq!(output, expected, "{workers} workers");
        }
    }
}

#[test]
fn no_chunk_is_given_out_after_a_panic() {
    let mut output = [0; 5_000];
    let text = panic_of(|| {
        JobPool::new(0).map_chunks("stop", &[1; 5_000], &mut output, {
            let calls = Cell::new(0);
            move |&n| {
                assert_ne!(calls.replace(calls.get() + 1), 40, "the 41st of a chunk");
                n
            }
        });
    });
    assert!(text.contains("the 41st of a chunk"), "{text}");
    // Its own chunk stopped there, and the 63 others never started.
    assert_eq!(output[..40], [1; 40]);
    assert_eq!(output[40..], [0; 4_960]);
}

#[test]
fn a_panic_with_any_payload_reaches_the_caller() {
    for workers in WORKERS {
        let pool = JobPool::new(workers);
        let mut output = [(); 100];
        let text = panic_of(|| {
            pool.map_chunks("plain", &[(); 100], &mut output, |()| panic!("plain text"));
        });
        assert_eq!(text, "job `plain` panicked: plain text");
        let text = panic_of(|| {
            pool.map_chunks("odd", &[(); 100], &mut output, |()| {
                std::panic::panic_any(7_u32);
            });
        });
        assert_eq!(text, "job `odd` panicked: a payload that is not text");
    }
}

/// Holds a count of its clones, and panics at the clone numbered `bad`.
struct BadClone {
    clones: Arc<AtomicUsize>,
    bad: usize,
}

impl Clone for BadClone {
    fn clone(&self) -> Self {
        let clone = self.clones.fetch_add(1, Ordering::Relaxed);
        assert_ne!(clone, self.bad, "a bad clone");
        Self {
            clones: Arc::clone(&self.clones),
            bad: self.bad,
        }
    }
}

/// Adds 1 to each element. It holds the whole of `held`, not its `bad`
/// alone, which a closure that names only that field would.
fn adding(held: BadClone) -> impl Fn(&usize) -> usize + Clone + Send + 'static {
    move |&n| {
        let _whole = &held;
        n + 1
    }
}

#[test]
fn a_function_whose_clone_panics_leaves_the_pool_whole() {
    let input: Vec<usize> = (0..640).collect();
    // The first clone, one while the workers hold chunks, and a late one.
    for bad in [0, 4, 60] {
        for workers in WORKERS {
            let pool = JobPool::new(workers);
            let clones = Arc::new(AtomicUsize::new(0));
            let held = BadClone {
                clones: Arc::clone(&clones),
                bad,
            };
            let mut output = vec![0; input.len()];
            let add = adding(held);
            let text = panic_of(|| pool.map_chunks("clone", &input, &mut output, add));
            let expected = "job `clone` panicked: assertion `left != right` failed: a bad clone";
            assert!(text.starts_with(expected), "{text}");
            // No clone is left on a worker, and the next loop, of the same
            // types, gets its own chunks back.
            assert_eq!(Arc::strong_count(&clones), 1, "{workers} workers");
            let held = BadClone {
                clones,
                bad: usize::MAX,
            };
            let add = adding(held);
            pool.map_chunks("clone", &input, &mut output, add);
            let expected: Vec<usize> = (1..=640).collect();
            assert_eq!(output, expected, "{workers} workers");
        }
    }
}

#[test]
#[should_panic(expected = "job `short`: the input and the output differ in length")]
fn slices_of_different_lengths_are_refused() {
    JobPool::new(1).map_chunks("short", &[1, 2, 3], &mut [0, 0], |&n| n);
}

#[test]
fn a_loop_inside_a_loop_runs_on_the_thread_it_is_called_on() {
    for workers in WORKERS {
        let pool = Arc::new(JobPool::new(workers));
        let inner = Arc::clone(&pool);
        let mut sums = [0; 100];
        let input: Vec<u32> = (0..100).collect();
        pool.map_chunks("outer", &input, &mut sums, move |&n| {
            let mut ran_on = [None; 80];
            inner.map_chunks("inner", &[n; 80], &mut ran_on, |&n| {
                Some((n, thread::current().id()))
            });
            let here = Some((n, thread::current().id()));
            ran_on.iter().filter(|&&ran| ran == here).count() as u32 + n
        });
        let expected: Vec<u32> = (80..180).collect();
        assert_eq!(sums[..], expected, "{workers} workers");
    }
}

#[test]
fn threads_that_share_a_pool_each_get_their_own_results() {
    let pool = JobPool::new(2);
    thread::scope(|scope| {
        for key in 0..4_u32 {
            let pool = &pool;
            scope.spawn(move || {
                let input: Vec<u32> = (0..500).collect();
                let expected: Vec<u32> = input.iter().map(|n| n * 10 + key).collect();
                for _ in 0..200 {
                    let mut output = vec![0; input.len()];
                    pool.map_chunks("share", &input, &mut output, move |n| n * 10 + key);
                    assert_eq!(output, expected);
                }
            });
        }
    });
}

#[test]
fn a_pool_keeps_two_chunks_a_worker_for_each_kind_of_loop() {
    let pool = JobPool::new(3);
    let spare = || pool.crew.lock().unwrap().spare.len();
    let (input, mut output) = (numbers(5_000), vec![0.0; 5_000]);
    let mut longer = vec![0.0_f64; 5_000];
    for _ in 0..10 {
        pool.map_chunks("round", &input, &mut output, rounded);
    }
    assert_eq!(spare(), 6);
    for _ in 0..10 {
        pool.map_chunks("widen", &input, &mut longer, |&n| f64::from(n));
        pool.map_chunks("round", &input, &mut output, rounded);
    }
    assert_eq!(spare(), 12);
    let widened: Vec<f64> = input.iter().map(|&n| f64::from(n)).collect();
    assert_eq!(longer, widened);
}

/// Counts itself out when its thread ends.
struct Leaving(Arc<AtomicUsize>);

impl Drop for Leaving {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

thread_local! {
    static LEAVING: RefCell<Option<Leaving>> = const { RefCell::new(None) };
}

#[test]
fn dropping_a_pool_waits_for_its_workers_to_end() {
    let pool = JobPool::new(3);
    let ended = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&ended);
    let caller = thread::current().id();
    // Four chunks: one for each worker, and the last for this thread.
    pool.map_chunks("leave", &[(); 4], &mut [(); 4], move |()| {
        if thread::current().id() != caller {
            let leaving = Leaving(Arc::clone(&counter));
            LEAVING.with(|slot| *slot.borrow_mut() = Some(leaving));
        }
    });
    assert_eq!(ended.load(Ordering::SeqCst), 0);
    drop(pool);
    assert_eq!(ended.load(Ordering::SeqCst), 3);
}

#[test]
fn a_pool_can_be_shared_between_threads_and_shows_its_workers() {
    fn shared<T: Send + Sync>() {}
    shared::<JobPool>();
    assert_eq!(
        format!("{:?}", JobPool::new(2)),
        "JobPool { workers: 2, .. }"
    );
}
