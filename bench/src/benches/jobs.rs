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

//! The job pool's benchmarks (M22.1, ADR-0128): a tick of movement for 5,000
//! entities, shared between all of the machine's cores, and on one.

use std::cell::RefCell;
use std::hint::black_box;
use std::num::NonZero;
use std::sync::Arc;
use std::thread;

use nadir_collision::{CollisionWorld, Contact, move_and_slide};
use nadir_core::Vec2;
use nadir_core::jobs::JobPool;

use super::collision::slide_world;
use crate::harness::Bencher;

/// What the loop needs of an entity: its index in the collision world, where
/// it is, and how far it moves.
type Mover = (u32, Vec2, Vec2);

thread_local! {
    /// The contacts of the move that this thread computes. A buffer in the
    /// loop's function would be a new one for each chunk.
    static CONTACTS: RefCell<Vec<Contact>> = const { RefCell::new(Vec::new()) };
}

/// The crowd of `collision_slide_5k`, its walls, and what the loop needs of
/// each of its bodies.
fn crowd() -> (Arc<CollisionWorld>, Vec<Mover>) {
    let (world, bodies) = slide_world();
    let movers = bodies
        .iter()
        .zip(0..)
        .map(|(&(_, at, _, velocity), index)| (index, at, velocity))
        .collect();
    (Arc::new(world), movers)
}

/// Moves every one of `movers` in `world`, writing where each ends.
fn move_all(pool: &JobPool, world: &Arc<CollisionWorld>, movers: &[Mover], ends: &mut [Vec2]) {
    let world = Arc::clone(world);
    pool.map_chunks("move", movers, ends, move |&(index, at, velocity)| {
        CONTACTS.with_borrow_mut(|contacts| move_and_slide(&world, index, at, velocity, contacts))
    });
}

/// Times [`move_all`] of the [`crowd`] with `workers` workers.
fn moves(bencher: &mut Bencher, workers: usize) {
    let (world, movers) = crowd();
    let mut ends = vec![Vec2::ZERO; movers.len()];
    let pool = JobPool::new(workers);
    bencher.iter(|| {
        move_all(&pool, &world, black_box(&movers), &mut ends);
        ends[0]
    });
}

/// `jobs_map_5k`: a tick of movement, the moves of `collision_slide_5k`,
/// shared by a worker for each of the machine's cores but one, and the
/// calling thread. The time depends on the number of cores.
pub(crate) fn map(bencher: &mut Bencher) {
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    moves(bencher, cores - 1);
}

/// `jobs_map_5k_alone`: the same with no workers: what one core takes.
pub(crate) fn map_alone(bencher: &mut Bencher) {
    moves(bencher, 0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Config;

    #[test]
    fn the_pool_moves_the_crowd_as_a_plain_loop_does() {
        let (world, movers) = crowd();
        let mut contacts = Vec::new();
        let expected: Vec<Vec2> = movers
            .iter()
            .map(|&(index, at, velocity)| {
                move_and_slide(&world, index, at, velocity, &mut contacts)
            })
            .collect();
        // Some moves are stopped, so the loop does what it is timed for.
        assert!(
            movers
                .iter()
                .zip(&expected)
                .any(|(mover, end)| mover.1 + mover.2 != *end)
        );
        for workers in [0, 3] {
            let mut ends = vec![Vec2::ZERO; movers.len()];
            move_all(&JobPool::new(workers), &world, &movers, &mut ends);
            assert_eq!(ends, expected, "{workers} workers");
        }
    }

    #[test]
    fn the_benchmarks_time_their_work() {
        for run in [map, map_alone] {
            let mut bencher = Bencher::new(Config::fast());
            run(&mut bencher);
            assert!(bencher.finish().unwrap().median_ns() > 0.0);
        }
    }
}
