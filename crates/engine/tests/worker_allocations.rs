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
//! are shared by worker threads (roadmap M22.2, ADR-0128), counted by the
//! allocation counter of the `dev` feature.
//!
//! The counter is the whole process's, so this file has one test: another
//! would allocate at the same time.
#![cfg(feature = "dev")]

use std::thread;
use std::time::Duration;

use nadir::collision::Danger;
use nadir::ecs::{FixedStage, World};
use nadir::prelude::*;
use nadir::process_alloc_counts;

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

/// A field of zones, with ships that circle over it, in an app with
/// `workers` workers.
fn field(workers: usize) -> App {
    let mut app = App::new(Config {
        threads: Workers::Count(workers),
        ..Config::default()
    })
    .add_fixed_system(FixedStage::Gameplay, "circle", circle);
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

#[test]
fn a_warm_tick_with_workers_allocates_nothing_on_any_thread() {
    for workers in [0, 1, 4] {
        let mut app = field(workers);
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
        let start = process_alloc_counts();
        for _ in 0..60 {
            app.update(TICK, &[]);
        }
        let warm = process_alloc_counts().since(start);
        assert_eq!(warm.allocations, 0, "{workers} workers: {warm:?}");
    }
}
