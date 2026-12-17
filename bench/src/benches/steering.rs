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

//! The steering benchmark (M15.6, ADR-0126): a tick of local avoidance for
//! a crowd of 1,000 agents.

use std::hint::black_box;

use nadir_collision::{
    Agent, Collider, CollisionWorld, Danger, Neighbor, Shape, avoid, neighbors, seek,
};
use nadir_core::{Pcg32, Vec2};

use crate::harness::Bencher;

/// How many agents steer.
const AGENTS: usize = 1_000;

/// The side of the square they cross, in pixels.
const MAP: f32 = 2_048.0;

/// One agent: where it is, where it heads, and how fast.
type Walker = (Agent, Vec2, f32);

/// [`AGENTS`] agents of 6 to 9 px anywhere in the square, each heading at
/// 60 to 120 px/s for a point anywhere in it, with the velocity it wants
/// as its velocity now; and 4 danger zones of 40 to 80 px. The same every
/// time.
fn crowd() -> (Vec<Walker>, Vec<Danger>) {
    let mut rng = Pcg32::new(0x7374_6565, 0);
    let anywhere = |rng: &mut Pcg32| Vec2::new(rng.range(0.0..MAP), rng.range(0.0..MAP));
    let walkers = (0..AGENTS)
        .map(|_| {
            let mut agent = Agent::new(anywhere(&mut rng), rng.range(6.0..9.0));
            let goal = anywhere(&mut rng);
            let speed = rng.range(60.0..120.0);
            agent.velocity = seek(agent.position, goal, speed);
            (agent, goal, speed)
        })
        .collect();
    let dangers = (0..4)
        .map(|_| Danger::new(anywhere(&mut rng), rng.range(40.0..80.0), 1.0))
        .collect();
    (walkers, dangers)
}

/// A tick of steering, as `nadir::steering` does it: for each agent, the
/// velocity it wants, its neighbors in `world` and the velocity that keeps
/// clear of them and of the dangers. It returns how many turned aside.
fn steer_all(
    world: &CollisionWorld,
    walkers: &[Walker],
    dangers: &[Danger],
    (found, near): (&mut Vec<u32>, &mut Vec<Neighbor>),
) -> usize {
    let mut turned = 0;
    for (index, &(agent, goal, speed)) in (0_u32..).zip(walkers) {
        let desired = seek(agent.position, goal, speed);
        neighbors(world, &agent, desired, Some(index), found);
        near.clear();
        near.extend(found.iter().map(|&other| {
            let (other_agent, other_goal, other_speed) = walkers[other as usize];
            let wants = seek(other_agent.position, other_goal, other_speed);
            Neighbor::of(world, other, wants)
        }));
        let chosen = avoid(&agent, black_box(desired), near, dangers);
        turned += usize::from(chosen != desired);
    }
    turned
}

/// The crowd's collision world: a circle for each agent, its index its id.
fn world_of(walkers: &[Walker]) -> CollisionWorld {
    let mut world = CollisionWorld::new();
    world.rebuild(walkers.iter().zip(0_u64..).map(|(&(agent, ..), id)| {
        let circle = Collider::solid(Shape::Circle {
            radius: agent.radius,
        });
        (id, agent.position, circle)
    }));
    world
}

/// `steering_1k`: a tick of the [`crowd`]'s steering ([`steer_all`]):
/// each of [`AGENTS`] agents finds its neighbors, up to eight, with a
/// circle query as far as it goes in twice its horizon, and tries 16 or
/// more velocities against them and the 4 dangers. The collision world is
/// built once, as the facade's `nadir::movement` builds it, and positions
/// are not written back, so every iteration does the same work.
pub(crate) fn steer(bencher: &mut Bencher) {
    let (walkers, dangers) = crowd();
    let world = world_of(&walkers);
    let (mut found, mut near) = (Vec::new(), Vec::new());
    bencher.iter(|| steer_all(&world, &walkers, &dangers, (&mut found, &mut near)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::Config;

    #[test]
    fn the_steering_benchmark_turns_a_share_of_its_agents() {
        let (walkers, dangers) = crowd();
        assert_eq!(walkers.len(), AGENTS);
        let world = world_of(&walkers);
        let (mut found, mut near) = (Vec::new(), Vec::new());
        let turned = steer_all(&world, &walkers, &dangers, (&mut found, &mut near));
        // Some turn aside, most go straight: a crowd, not a jam. 396 when
        // it was written.
        assert!(
            (200..=600).contains(&turned),
            "{turned} of {AGENTS} turned aside"
        );
    }

    #[test]
    fn the_benchmark_times_its_work() {
        let mut bencher = Bencher::new(Config::fast());
        steer(&mut bencher);
        let measurement = bencher.finish().unwrap();
        assert!(measurement.median_ns() > 0.0);
    }
}
