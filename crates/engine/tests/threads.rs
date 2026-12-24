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

//! That the worker threads of [`Config::threads`], and the parallel schedule
//! ([`Config::schedule`]), change nothing but the time a tick takes (roadmap
//! M22.2 and M22.6, ADR-0128): a crowd of 5,000 ships that
//! steer round each other, a quarter of them triggers, reaches the same
//! world hashes, and sends the same trigger events in the same order, with
//! no workers, with one and with four, under either schedule.
//!
//! The crowd is large enough for the engine to share both of the loops it
//! splits: `nadir::steering`, from 128 entities, and `nadir::triggers`,
//! from 1,000 triggers. Under the parallel schedule a system of the game's
//! runs beside each of the two.

use std::thread;
use std::time::Duration;

use nadir::collision::{Danger, seek};
use nadir::ecs::{Component, Events, FixedStage, World};
use nadir::prelude::*;
use nadir::world_hash;

/// How many ships steer.
const SHIPS: usize = 5_000;

/// How many ticks each run takes, and how often it hashes the world.
const TICKS: usize = 600;
const HASH_EVERY: usize = 50;

/// The side of the square the ships cross, in pixels.
const SIDE: f32 = 6_000.0;

/// How far ahead a ship looks, in seconds: half the default, as an
/// unoptimized build takes a minute with that.
const HORIZON: f32 = 0.5;

/// A tick, as the app's clock counts it.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Where a ship heads.
#[derive(Clone, Copy)]
struct Goal(Vec2);

impl Component for Goal {}

/// What a run did beside the hashes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Heard {
    /// How many trigger events were sent.
    events: u64,
    /// Those events, folded in the order they were sent.
    fold: u64,
    /// How often a ship was steered aside from where it headed.
    dodges: u64,
}

/// Each ship heads for its goal, then back across the middle.
fn head_for_goals(world: &World, _: &Tick) {
    let transforms = world.read::<Transform>();
    let mut goals = world.write::<Goal>();
    for (entity, steering) in world.write::<Steering>().iter_mut() {
        if let (Some(goal), Some(at)) = (goals.get_mut(entity), transforms.get(entity)) {
            if at.position.distance(goal.0) < 20.0 {
                goal.0 = Vec2::splat(SIDE) - goal.0;
            }
            steering.desired = seek(at.position, goal.0, 60.0);
        }
    }
}

/// Notes the tick's trigger events and dodges in [`Heard`].
fn listen(world: &World, _: &Tick) {
    let mut heard = world.resource_mut::<Heard>();
    let velocities = world.read::<Velocity>();
    let steerings = world.read::<Steering>();
    let dodged = steerings.iter().filter(|&(ship, steering)| {
        velocities
            .get(ship)
            .is_some_and(|velocity| velocity.0 != steering.desired)
    });
    heard.dodges += dodged.count() as u64;
    let mut hear = |kind: u64, trigger: Entity, other: Entity| {
        for part in [kind, trigger.index().into(), other.index().into()] {
            heard.fold = (heard.fold ^ part).wrapping_mul(0x0100_0000_01b3);
        }
        heard.events += 1;
    };
    let entered = world.resource::<Events<TriggerEnter>>();
    for event in entered.tick_events() {
        hear(1, event.trigger, event.other);
    }
    let exited = world.resource::<Events<TriggerExit>>();
    for event in exited.tick_events() {
        hear(2, event.trigger, event.other);
    }
}

/// Every tick's goals, folded in the order of the ships.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Course(u64);

/// Folds the goals into [`Course`]. `nadir::steering` uses neither, so the
/// two may run at the same time.
fn note_goals(world: &World, _: &Tick) {
    let mut course = world.resource_mut::<Course>();
    for (_, goal) in world.read::<Goal>().iter() {
        course.0 = fold(course.0, goal.0);
    }
}

/// Every tick's places, folded in the order of the ships.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Track(u64);

/// Folds where the ships are into [`Track`]. `nadir::triggers` reads that
/// too, so the two may run at the same time.
fn note_places(world: &World, _: &Tick) {
    let mut track = world.resource_mut::<Track>();
    for (_, at) in world.read::<Transform>().iter() {
        track.0 = fold(track.0, at.position);
    }
}

/// `at`, folded into `into`, to the bit.
fn fold(into: u64, at: Vec2) -> u64 {
    let bits = u64::from(at.x.to_bits()) << 32 | u64::from(at.y.to_bits());
    (into ^ bits).wrapping_mul(0x0100_0000_01b3)
}

/// What a run with `workers` workers under `schedule` comes to: the world's
/// hash every [`HASH_EVERY`] ticks, what was heard, and what was noted.
fn run(workers: usize, schedule: ScheduleMode) -> (Vec<u64>, Heard, Course, Track) {
    let mut app = App::new(Config {
        threads: Workers::Count(workers),
        schedule,
        ..Config::default()
    })
    .insert_resource(Course::default())
    .insert_resource(Track::default())
    .add_fixed_system_with(
        FixedStage::Gameplay,
        "head_for_goals",
        head_for_goals,
        Access::new()
            .reads::<Transform>()
            .writes::<Goal>()
            .writes::<Steering>(),
    )
    .add_fixed_system_with(
        FixedStage::Movement,
        "note_goals",
        note_goals,
        Access::new().reads::<Goal>().writes_resource::<Course>(),
    )
    .add_fixed_system_with(
        FixedStage::PostMovement,
        "note_places",
        note_places,
        Access::new()
            .reads::<Transform>()
            .writes_resource::<Track>(),
    )
    .add_fixed_system_with(
        FixedStage::PostMovement,
        "listen",
        listen,
        Access::new()
            .reads::<Velocity>()
            .reads::<Steering>()
            .reads_events::<TriggerEnter>()
            .reads_events::<TriggerExit>()
            .writes_resource::<Heard>(),
    );
    let world = app.world_mut();
    world.register::<Goal>();
    world.insert_resource(Heard::default());
    let mut rng = Pcg32::new(0x7468_7265, 0);
    let mut anywhere = || Vec2::new(rng.range(0.0..SIDE), rng.range(0.0..SIDE));
    for index in 0..SHIPS {
        let circle = Shape::Circle { radius: 6.0 };
        let collider = if index % 4 == 0 {
            Collider::trigger(circle)
        } else {
            Collider::solid(circle)
        };
        world
            .spawn()
            .with(Transform::at(anywhere()))
            .with(collider)
            .with(Steering {
                horizon: HORIZON,
                ..Steering::new(7.0)
            })
            .with(Goal(anywhere()));
    }
    for _ in 0..4 {
        let danger = Danger::new(anywhere(), 60.0, 1.0);
        world.resource_mut::<Dangers>().add(danger);
    }
    let hashes = (0..TICKS / HASH_EVERY)
        .map(|_| {
            for _ in 0..HASH_EVERY {
                app.update(TICK, &[]);
            }
            world_hash(app.world())
        })
        .collect();
    let world = app.world();
    let heard = *world.resource::<Heard>();
    let (course, track) = (*world.resource::<Course>(), *world.resource::<Track>());
    (hashes, heard, course, track)
}

#[test]
fn a_crowd_reaches_the_same_hashes_with_any_number_of_workers_and_either_schedule() {
    // The runs share the machine, so that the test takes as long as the
    // slowest of them.
    let [alone, one, four, parallel] = [
        (0, ScheduleMode::Serial),
        (1, ScheduleMode::Serial),
        (4, ScheduleMode::Serial),
        (4, ScheduleMode::Parallel),
    ]
    .map(|(workers, schedule)| thread::spawn(move || run(workers, schedule)))
    .map(|run| run.join().expect("the run does not panic"));
    let (hashes, heard, ..) = &alone;
    // The crowd moved all along, dodged, and met triggers.
    assert!(hashes.windows(2).all(|pair| pair[0] != pair[1]));
    assert!(heard.events > 1_000, "{heard:?}");
    assert!(heard.dodges > 10_000, "{heard:?}");
    assert_eq!(one, alone, "1 worker, against none");
    assert_eq!(four, alone, "4 workers, against none");
    assert_eq!(parallel, alone, "the parallel schedule, against none");
}
