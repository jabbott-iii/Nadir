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

//! The saved timers' benchmarks (M15.1): a tick of the facade with 100,000
//! timers waiting, and a cancel among them.

use std::hint::black_box;

use nadir::ecs::{Events, FixedStage, World};
use nadir::{App, Config, TimerFired, TimerKey, Timers};
use nadir_core::time::Tick;

use super::facade::{SETTLE_TICKS, TICK};
use crate::harness::Bencher;

nadir::scene::reflect_struct! {
    /// A benchmark's timer: its number.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Job {
        id: u32,
    }
}

impl TimerKey for Job {}

/// How many timers wait.
const TIMERS: u32 = 100_000;

/// The wait, or the period, of the timer `id`: 60 to 6,059 ticks (1 to
/// 101 s), spread over the timers by a multiplicative hash.
fn wait(id: u32) -> u64 {
    60 + u64::from(id.wrapping_mul(2_654_435_761) % 6_000)
}

/// Schedules each timer of an odd number again as it fires, so that as many
/// wait from one tick to the next.
fn again(world: &World, _tick: &Tick) {
    let fired = world.resource::<Events<TimerFired<Job>>>();
    let mut timers = world.resource_mut::<Timers>();
    for fired in fired.tick_events() {
        if fired.key.id % 2 == 1 {
            timers.schedule_in(wait(fired.key.id), fired.key);
        }
    }
}

/// The app of both benchmarks: [`TIMERS`] timers, those of an even number
/// repeating and the rest scheduled again by [`again`] as they fire, each
/// every [`wait`] ticks.
fn app() -> App {
    let app = App::new(Config::default())
        .add_timers::<Job>()
        .add_fixed_system(FixedStage::Gameplay, "again", again);
    {
        let mut timers = app.world().resource_mut::<Timers>();
        for id in 0..TIMERS {
            let key = Job { id };
            if id % 2 == 0 {
                timers.schedule_every(wait(id), key);
            } else {
                timers.schedule_in(wait(id), key);
            }
        }
    }
    app
}

/// `timers_tick_100k`: a frame of one tick, through `App::update`, with
/// 100,000 timers waiting 1 to 101 s, half repeating and half scheduled
/// again as they fire: about 77 fire in a tick, each taken off its heap and
/// put back, and sent as an event that a system reads. Nothing else is in
/// the world.
pub(crate) fn tick(bencher: &mut Bencher) {
    let mut app = app();
    for _ in 0..SETTLE_TICKS {
        app.update(TICK, &[]);
    }
    bencher.iter(|| {
        app.update(black_box(TICK), &[]);
        app.world().resource::<Timers>().len()
    });
}

/// `timers_cancel_100k`: a cancel of one key among 100,000 timers, which
/// looks at each of them, then the timer scheduled again, so that 100,000
/// wait for the next.
pub(crate) fn cancel(bencher: &mut Bencher) {
    let app = app();
    let mut id = 0;
    bencher.iter(|| {
        let mut timers = app.world().resource_mut::<Timers>();
        let key = Job { id };
        let cancelled = timers.cancel(black_box(&key));
        timers.schedule_in(wait(id), key);
        id = (id + 1) % TIMERS;
        cancelled
    });
}
