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

//! That a warm tick allocates nothing on any thread when the engine's loops
//! are shared by worker threads, or when the parallel schedule runs systems
//! on them, also while every worker is late (roadmap M16.2 and M16.8,
//! ADR-0128), counted by the allocation counter of the `dev` feature.
//!
//! The counter is the whole process's, so this file has one test: another
//! would allocate at the same time.
#![cfg(feature = "dev")]

use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;

use nadir::collision::Danger;
use nadir::ecs::{FixedStage, FrameStage, World};
use nadir::jobs::{BackgroundJob, JobPool};
use nadir::prelude::*;
use nadir::{AllocCounts, process_alloc_counts};

/// How many ships steer, and how many triggers they cross: enough for the
/// engine to share both loops.
const SHIPS: usize = 300;
const ZONES: usize = 1_100;

/// A tick, as the app's clock counts it.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Each ship circles the middle of the field, round the others.
fn circle(world: &World, _: &Tick) {
    let transforms = world.read::<Transform>();
    for (entity, steering) in world.write::<Steering>().iter_mut() {
        if let Some(at) = transforms.get(entity) {
            let out = at.position.normalize_or_zero();
            steering.desired = Vec2::new(-out.y, out.x) * 80.0;
        }
    }
}

/// Where as many systems as there are threads wait for each other, so that
/// each thread runs one of them every tick.
struct Meeting(Barrier);

/// How many scopes each of those systems records.
struct Scopes(u32);

/// Reads the ships beside the other systems, and waits for them.
fn look(world: &World, _: &Tick) {
    let transforms = world.read::<Transform>();
    let ships = world.read::<Steering>();
    assert!(ships.iter().all(|(ship, _)| transforms.contains(ship)));
    for _ in 0..world.resource::<Scopes>().0 {
        nadir_core::profile_scope!("look");
    }
    world.resource::<Meeting>().0.wait();
}

/// Does nothing, beside the frame's others.
fn rest(_: &World, _: &Frame) {}

/// The names of the systems that meet: one for each thread. As many rest in
/// each frame.
const LOOKS: [&str; 5] = ["look_0", "look_1", "look_2", "look_3", "look_4"];

/// A field of zones, with ships that circle over it, in an app with
/// `workers` workers. Under the parallel schedule each thread runs a system
/// of its own in every tick, and the ticks and the frames each invite every
/// worker.
fn field(workers: usize, schedule: ScheduleMode) -> App {
    let mut app = App::new(Config {
        threads: Workers::Count(workers),
        schedule,
        ..Config::default()
    })
    .add_fixed_system_with(
        FixedStage::Gameplay,
        "circle",
        circle,
        Access::new().reads::<Transform>().writes::<Steering>(),
    );
    if schedule == ScheduleMode::Parallel {
        app = app
            .insert_resource(Meeting(Barrier::new(workers + 1)))
            .insert_resource(Scopes(1));
        for name in &LOOKS[..=workers] {
            let access = Access::new()
                .reads::<Transform>()
                .reads::<Steering>()
                .reads_resource::<Meeting>()
                .reads_resource::<Scopes>();
            app = app
                .add_fixed_system_with(FixedStage::Gameplay, name, look, access)
                .add_frame_system_with(FrameStage::Animate, name, rest, Access::new());
        }
    }
    let world = app.world_mut();
    let place = |index: usize, across: usize, step: f32| {
        let (x, y) = (index % across, index / across);
        let half = across as f32 * step / 2.0;
        Vec2::new(x as f32 * step - half, y as f32 * step - half)
    };
    for index in 0..ZONES {
        world
            .spawn()
            .with(Transform::at(place(index, 33, 24.0)))
            .with(Collider::trigger(Shape::Circle { radius: 9.0 }));
    }
    for index in 0..SHIPS {
        world
            .spawn()
            .with(Transform::at(place(index, 17, 40.0)))
            .with(Collider::solid(Shape::Circle { radius: 6.0 }))
            .with(Steering::new(7.0));
    }
    let danger = Danger::new(Vec2::new(150.0, 0.0), 30.0, 1.0);
    world.resource_mut::<Dangers>().add(danger);
    app
}

/// What `ticks` ticks of `app` allocate, on every thread.
fn allocated(app: &mut App, ticks: u32) -> AllocCounts {
    let start = process_alloc_counts();
    for _ in 0..ticks {
        app.update(TICK, &[]);
    }
    process_alloc_counts().since(start)
}

/// What 10 ticks allocate while each of the `workers` that `app` has runs a
/// background job, so that none takes up an invitation to run its systems.
fn allocated_with_late_workers(app: &mut App, workers: usize) -> AllocCounts {
    // This thread runs every system, so none waits for another. Where std's
    // locks are pthread's, as on macOS, a barrier allocates when first used:
    // here, then, so that it isn't counted.
    let alone = Barrier::new(1);
    alone.wait();
    let world = app.world_mut();
    world.insert_resource(Meeting(alone));
    world.insert_resource(Scopes(1));
    let background = world.resource::<JobPool>().background();
    let (hold, begun) = (Arc::new(()), Arc::new(Barrier::new(workers + 1)));
    let jobs: Vec<_> = (0..workers)
        .map(|_| {
            let (held, begun) = (Arc::downgrade(&hold), Arc::clone(&begun));
            background.spawn("hold", move || {
                begun.wait();
                // Until `hold` is dropped. To wait for a message could
                // allocate, and be counted.
                while held.strong_count() > 0 {
                    thread::sleep(Duration::from_millis(1));
                }
            })
        })
        .collect();
    begun.wait();
    let late = allocated(app, 10);
    // The ticks' and the frames', one of each for every worker. The pool has
    // room from the start for these, and no more.
    assert_eq!(
        format!("{background:?}"),
        format!("Background {{ waiting: {}, .. }}", 2 * workers)
    );
    drop(hold);
    jobs.into_iter().for_each(BackgroundJob::wait);
    late
}

#[test]
fn a_warm_tick_with_workers_allocates_nothing_on_any_thread() {
    for (workers, schedule) in [
        (0, ScheduleMode::Serial),
        (1, ScheduleMode::Serial),
        (4, ScheduleMode::Serial),
        (1, ScheduleMode::Parallel),
        (4, ScheduleMode::Parallel),
    ] {
        let mut app = field(workers, schedule);
        // Until the lists have grown as far as the ships take them, with
        // pauses at first: a worker allocates the first time it waits for a
        // chunk. The zones fill every cell of the hash that the ships cross,
        // so it does not grow.
        for tick in 0..120 {
            app.update(TICK, &[]);
            if tick < 20 {
                thread::sleep(Duration::from_millis(5));
            }
        }
        if schedule == ScheduleMode::Parallel {
            // More on each thread than it has recorded in a tick so far.
            app.world_mut().resource_mut::<Scopes>().0 = 100;
        }
        let warm = allocated(&mut app, 60);
        assert_eq!(
            warm.allocations, 0,
            "{workers} workers, {schedule:?}: {warm:?}"
        );
        if schedule == ScheduleMode::Parallel {
            let late = allocated_with_late_workers(&mut app, workers);
            assert_eq!(late.allocations, 0, "{workers} late workers: {late:?}");
        }
    }
}
