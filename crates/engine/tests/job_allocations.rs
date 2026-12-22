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

//! What background jobs allocate (roadmap M22.3, ADR-0128), counted by the
//! allocation counter of the `dev` feature: nothing in a tick that starts
//! none, whether one runs or lands in it, and a few times in a tick that
//! does.
//!
//! The counter is the whole process's, so this file has one test: another
//! would allocate at the same time.
#![cfg(feature = "dev")]

use std::thread;
use std::time::Duration;

use nadir::prelude::*;
use nadir::{AllocCounts, process_alloc_counts};

/// A tick, as the app's clock counts it.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// How many ticks a job takes to land, and how often one starts.
const WAIT: u64 = 3;
const EVERY: u64 = 10;

/// Runs a tick of `app`, and gives what every thread allocated in it and in
/// the pause after it, in which a worker runs the jobs it has.
fn tick(app: &mut App) -> AllocCounts {
    let start = process_alloc_counts();
    app.update(TICK, &[]);
    thread::sleep(Duration::from_millis(1));
    process_alloc_counts().since(start)
}

/// The sum of the first `count` squares: work that allocates nothing.
fn squares(count: u64) -> u64 {
    (1..=count).map(|n| n * n).sum()
}

#[test]
fn only_a_tick_that_starts_a_job_allocates() {
    for workers in [0, 1, 4] {
        let mut app = App::new(Config {
            threads: Workers::Count(workers),
            ..Config::default()
        });
        let mut landed = 0;
        for round in 0..20 {
            let started = process_alloc_counts();
            let job = {
                let mut jobs = app.world().resource_mut::<Jobs>();
                jobs.spawn("squares", 1_000, squares, WAIT)
            };
            let started = process_alloc_counts().since(started);
            for index in 1..=EVERY {
                let quiet = tick(&mut app);
                if let Some(sum) = app.world().resource_mut::<Jobs>().take(job) {
                    assert_eq!((index, sum), (WAIT, 333_833_500));
                    landed += 1;
                }
                // The first rounds warm the app and its workers up.
                if round >= 10 {
                    assert_eq!(quiet.allocations, 0, "{workers} workers: {quiet:?}");
                }
            }
            // The job's shared slot, its function, and the box the `Jobs`
            // hold it in; on macOS, the slot's mutex and condition variable
            // too, which std allocates there.
            if round >= 10 {
                assert!(
                    (3..=5).contains(&started.allocations),
                    "{workers} workers: {started:?}"
                );
            }
        }
        assert_eq!(landed, 20);
    }
}
