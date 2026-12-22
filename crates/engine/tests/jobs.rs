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

//! That a warm job pool allocates nothing, on any thread (M22.1, ADR-0128),
//! counted by the allocation counter of the `dev` feature. It is here because
//! nadir-core, which has the pool, may not depend on nadir-platform, which
//! has the counter.
//!
//! The counter is the whole process's, so this file has one test: another
//! would allocate at the same time.
#![cfg(feature = "dev")]

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use nadir::{AllocCounts, process_alloc_counts};
use nadir_core::Vec2;
use nadir_core::jobs::JobPool;

/// The allocations of `run`, on every thread.
fn allocated(run: impl FnOnce()) -> AllocCounts {
    let start = process_alloc_counts();
    run();
    process_alloc_counts().since(start)
}

#[test]
fn a_warm_pool_shares_loops_without_allocating() {
    let positions: Vec<Vec2> = (0..5_000).map(|i| Vec2::new(i as f32, 1.0)).collect();
    let ids: Vec<u32> = (0..3_000).collect();
    let mut moved = vec![Vec2::ZERO; positions.len()];
    let mut hashes = vec![0_u64; ids.len()];
    let step = Arc::new(Vec2::new(0.5, -0.5));
    for workers in [0, 1, 3, 7] {
        let pool = JobPool::new(workers);
        // Two kinds of loop, one after the other, as a tick has them.
        let mut tick = || {
            let shared = Arc::clone(&step);
            pool.map_chunks("move", &positions, &mut moved, move |&at| at + *shared);
            pool.map_chunks("hash", &ids, &mut hashes, |&id| u64::from(id) * 31);
        };
        // The first loops make the chunks, and a worker allocates the first
        // time it waits for one: each does in the pauses.
        let first = allocated(|| {
            for _ in 0..20 {
                tick();
                thread::sleep(Duration::from_millis(5));
            }
        });
        // The count sees the workers' allocations, and the chunks'.
        assert_eq!(first.allocations > 0, workers > 0, "{first:?}");

        let warm = allocated(|| (0..1_000).for_each(|_| tick()));
        assert_eq!(warm.allocations, 0, "{workers} workers: {warm:?}");
        assert_eq!(moved[4_999], Vec2::new(4_999.5, 0.5));
        assert_eq!(hashes[2_999], 2_999 * 31);
    }
}
