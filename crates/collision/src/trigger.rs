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

//! [`Triggers`]: which triggers began and stopped overlapping what, tick
//! by tick.

use std::sync::Arc;

use nadir_core::jobs::JobPool;

use crate::geometry;
use crate::{ColliderKind, CollisionWorld};

/// A trigger and a collider it overlaps, by the ids the caller gave them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TriggerPair {
    /// The trigger's id.
    pub trigger: u64,
    /// The id of the collider it overlaps.
    pub other: u64,
}

/// The pairs of a trigger and a collider it overlaps, from one
/// [`update`](Self::update) to the next: which began, which ended.
///
/// A trigger detects another collider, solid or trigger, when its mask has
/// the other's layer and their shapes overlap. Pairs are by id, sorted,
/// so the same ticks give the same pairs in the same order; and as ids
/// last across rebuilds, a pair that goes on overlapping is not reported
/// again. A collider that leaves the world ends its pairs. Colliders with
/// one id are one body (ADR-0117): a trigger never detects one with its
/// own id, and two with one id in a trigger are one pair.
///
/// The buffers are kept, so a steady number of pairs allocates nothing.
#[derive(Debug, Default)]
pub struct Triggers {
    current: Vec<TriggerPair>,
    previous: Vec<TriggerPair>,
    entered: Vec<TriggerPair>,
    exited: Vec<TriggerPair>,
    /// The world's triggers, by index, for [`update_with`](Self::update_with).
    triggers: Vec<u32>,
    /// What each of `triggers` overlaps.
    found: Vec<Found>,
}

/// The fewest triggers whose searches [`Triggers::update_with`] shares
/// between threads. Fewer take less time than waking the workers does: on an
/// 8-core machine, sharing is slower for 500 circles and faster for 1,000.
const LEAST_SHARED: usize = 1_000;

/// The most colliders that [`Found`] holds for one trigger.
const MOST_FOUND: usize = 8;

/// What one trigger overlaps, in the fixed size that a pool's loop returns.
#[derive(Clone, Copy, Debug)]
struct Found {
    /// How many colliders it overlaps. Past [`MOST_FOUND`], `others` lacks
    /// the rest.
    count: usize,
    /// Their indices in the world, the first `count` of them.
    others: [u32; MOST_FOUND],
}

impl Found {
    const NONE: Self = Self {
        count: 0,
        others: [0; MOST_FOUND],
    };

    /// What `trigger` overlaps in `world`.
    fn of(world: &CollisionWorld, trigger: u32) -> Self {
        let mut found = Self::NONE;
        overlaps(world, trigger, |other| {
            if let Some(place) = found.others.get_mut(found.count) {
                *place = other;
            }
            found.count += 1;
        });
        found
    }
}

/// Whether collider `index` of `world` is a trigger.
fn is_trigger(world: &CollisionWorld, index: u32) -> bool {
    world.kept(index).kind == ColliderKind::Trigger
}

/// Calls `each` with every collider of `world` that `trigger` detects: one
/// on a layer of its mask, of another body, whose shape overlaps its own.
fn overlaps(world: &CollisionWorld, trigger: u32, mut each: impl FnMut(u32)) {
    let mask = world.kept(trigger).mask;
    let placed = world.placed(trigger);
    let id = world.id(trigger);
    world.candidates(placed.bounds(), |other| {
        // Not the trigger, nor another collider of its body.
        if world.id(other) != id
            && mask.intersects(world.kept(other).layer)
            && geometry::overlaps(placed, world.placed(other))
        {
            each(other);
        }
    });
}

/// The pair of colliders `trigger` and `other` of `world`, by their ids.
fn pair(world: &CollisionWorld, trigger: u32, other: u32) -> TriggerPair {
    TriggerPair {
        trigger: world.id(trigger),
        other: world.id(other),
    }
}

impl Triggers {
    /// No pairs yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Finds the pairs that overlap in `world` now, and compares them with
    /// the last update's.
    pub fn update(&mut self, world: &CollisionWorld) {
        self.begin();
        for trigger in (0..world.len() as u32).filter(|&index| is_trigger(world, index)) {
            overlaps(world, trigger, |other| {
                self.current.push(pair(world, trigger, other));
            });
        }
        self.compare();
    }

    /// [`update`](Self::update), with the triggers' searches shared between
    /// `pool`'s workers and the calling thread, for a world of many
    /// triggers. The pairs are the same, in the same order, with any number
    /// of workers.
    ///
    /// Fewer than 1,000 triggers are searched on the calling thread, as
    /// waking the workers would take longer. The world is in an [`Arc`]
    /// because the workers read it while they search. None of them holds it
    /// once this returns, so [`Arc::get_mut`] gives it back to a caller
    /// that shares it with nothing else.
    ///
    /// The buffers are kept, so once the pool is warm
    /// ([`JobPool::map_chunks`]) a steady number of triggers and pairs
    /// allocates nothing on any thread.
    pub fn update_with(&mut self, pool: &JobPool, world: &Arc<CollisionWorld>) {
        self.triggers.clear();
        if pool.workers() > 0 {
            let all = 0..world.len() as u32;
            self.triggers
                .extend(all.filter(|&index| is_trigger(world, index)));
        }
        if self.triggers.len() < LEAST_SHARED {
            self.update(world);
            return;
        }
        self.begin();
        self.found.resize(self.triggers.len(), Found::NONE);
        let shared = Arc::clone(world);
        pool.map_chunks(
            "triggers",
            &self.triggers,
            &mut self.found,
            move |&trigger| Found::of(&shared, trigger),
        );
        for (&trigger, found) in self.triggers.iter().zip(&self.found) {
            match found.others.get(..found.count) {
                Some(others) => {
                    let pairs = others.iter().map(|&other| pair(world, trigger, other));
                    self.current.extend(pairs);
                }
                // More than `found` holds: searched again, for all of them.
                None => overlaps(world, trigger, |other| {
                    self.current.push(pair(world, trigger, other));
                }),
            }
        }
        self.compare();
    }

    /// Makes the last update's pairs the ones to compare with, and empties
    /// `current` for this one's.
    fn begin(&mut self) {
        std::mem::swap(&mut self.current, &mut self.previous);
        self.current.clear();
    }

    /// Sorts this update's pairs, and finds which of them began and which of
    /// the last update's ended.
    fn compare(&mut self) {
        self.current.sort_unstable();
        self.current.dedup();

        self.entered.clear();
        self.exited.clear();
        let (mut now, mut before) = (0, 0);
        while now < self.current.len() || before < self.previous.len() {
            match (self.current.get(now), self.previous.get(before)) {
                (Some(a), Some(b)) if a == b => {
                    now += 1;
                    before += 1;
                }
                (Some(&a), Some(b)) if a < *b => {
                    self.entered.push(a);
                    now += 1;
                }
                (Some(&a), None) => {
                    self.entered.push(a);
                    now += 1;
                }
                (_, Some(&b)) => {
                    self.exited.push(b);
                    before += 1;
                }
                (None, None) => break,
            }
        }
    }

    /// The pairs that began to overlap in the last update, sorted.
    pub fn entered(&self) -> &[TriggerPair] {
        &self.entered
    }

    /// The pairs that stopped overlapping in the last update, sorted.
    pub fn exited(&self) -> &[TriggerPair] {
        &self.exited
    }

    /// The pairs that overlap as of the last update, sorted.
    pub fn overlapping(&self) -> &[TriggerPair] {
        &self.current
    }

    /// The capacity of each buffer, to check that a steady tick keeps
    /// them.
    #[cfg(test)]
    pub(crate) fn capacities(&self) -> [usize; 6] {
        [
            self.current.capacity(),
            self.previous.capacity(),
            self.entered.capacity(),
            self.exited.capacity(),
            self.triggers.capacity(),
            self.found.capacity(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use nadir_core::{Pcg32, Vec2};

    use super::*;
    use crate::{Collider, ConvexPolygon, LayerMask, Shape};

    fn pair(trigger: u64, other: u64) -> TriggerPair {
        TriggerPair { trigger, other }
    }

    #[test]
    fn pairs_enter_once_and_exit_once() {
        let zone = Collider::trigger(Shape::Circle { radius: 10.0 });
        let player = Collider::solid(Shape::Aabb { half: Vec2::ONE });
        let ghost = Collider {
            layer: LayerMask::bit(5),
            ..player
        };
        let picky = Collider {
            mask: LayerMask::bit(0),
            ..zone
        };
        let mut world = CollisionWorld::new();
        let mut triggers = Triggers::new();
        let tick = |world: &mut CollisionWorld, triggers: &mut Triggers, x: f32| {
            world.rebuild([
                (7, Vec2::ZERO, zone),
                (9, Vec2::new(x, 0.0), player),
                (3, Vec2::new(x, 0.0), ghost),
                (4, Vec2::new(0.0, 100.0), picky),
            ]);
            triggers.update(world);
        };

        tick(&mut world, &mut triggers, 50.0);
        assert!(triggers.entered().is_empty() && triggers.overlapping().is_empty());
        tick(&mut world, &mut triggers, 5.0);
        assert_eq!(triggers.entered(), [pair(7, 3), pair(7, 9)]);
        tick(&mut world, &mut triggers, 4.0);
        assert!(triggers.entered().is_empty() && triggers.exited().is_empty());
        assert_eq!(triggers.overlapping(), [pair(7, 3), pair(7, 9)]);
        // The player and the ghost leave the world: their pairs end.
        world.rebuild([(7, Vec2::ZERO, zone)]);
        triggers.update(&world);
        assert_eq!(triggers.exited(), [pair(7, 3), pair(7, 9)]);
        assert!(triggers.overlapping().is_empty());
    }

    #[test]
    fn a_trigger_never_detects_its_own_body_and_two_parts_are_one_pair() {
        let zone = Collider::trigger(Shape::Circle { radius: 10.0 });
        let part = Collider::solid(Shape::Aabb { half: Vec2::ONE });
        let mut world = CollisionWorld::new();
        let mut triggers = Triggers::new();
        // The zone's own body: a second trigger and a solid part, both
        // inside it. Then two parts of id 9, both inside it too.
        world.rebuild([
            (7, Vec2::ZERO, zone),
            (7, Vec2::new(2.0, 0.0), zone),
            (7, Vec2::new(-2.0, 0.0), part),
            (9, Vec2::new(4.0, 0.0), part),
            (9, Vec2::new(-4.0, 0.0), part),
        ]);
        triggers.update(&world);
        assert_eq!(triggers.entered(), [pair(7, 9)]);
        // One part of 9 leaves: the pair goes on.
        world.rebuild([
            (7, Vec2::ZERO, zone),
            (9, Vec2::new(4.0, 0.0), part),
            (9, Vec2::new(-40.0, 0.0), part),
        ]);
        triggers.update(&world);
        assert!(triggers.entered().is_empty() && triggers.exited().is_empty());
        assert_eq!(triggers.overlapping(), [pair(7, 9)]);
    }

    #[test]
    fn a_turned_polygon_detects_what_its_outline_overlaps() {
        // A blade 40 px long along x, turned a quarter turn to point down,
        // and a coin of radius 1 beside its tip or below it.
        let blade = [
            Vec2::new(0.0, -1.0),
            Vec2::new(40.0, 0.0),
            Vec2::new(0.0, 1.0),
        ];
        let blade = Collider::trigger(Shape::Polygon(
            ConvexPolygon::new(&blade).expect("a triangle"),
        ));
        let coin = Collider::solid(Shape::Circle { radius: 1.0 });
        let mut world = CollisionWorld::new();
        let mut triggers = Triggers::new();
        let quarter = std::f32::consts::FRAC_PI_2;
        for (coin_at, touching) in [
            (Vec2::new(30.0, 0.0), false),
            (Vec2::new(0.0, 30.0), true),
            (Vec2::new(0.0, 41.0), false),
            (Vec2::new(0.0, 40.9), true),
        ] {
            world.rebuild_turned([(1, Vec2::ZERO, quarter, blade), (2, coin_at, 0.0, coin)]);
            triggers.update(&world);
            let expected: &[TriggerPair] = if touching { &[pair(1, 2)] } else { &[] };
            assert_eq!(triggers.overlapping(), expected, "{coin_at:?}");
        }
    }

    /// A crowd over `side` × `side` pixels in the `tick`th place of its
    /// walk: the first `triggers` colliders are triggers, and as many solids
    /// follow.
    fn crowd(triggers: usize, side: f32, tick: u32) -> Arc<CollisionWorld> {
        let mut rng = Pcg32::new(0x7472_6967, 0);
        let mut world = CollisionWorld::new();
        world.rebuild((0..2 * triggers as u64).map(|id| {
            let from = Vec2::new(rng.range(0.0..side), rng.range(0.0..side));
            let by = Vec2::new(rng.range(-6.0..6.0), rng.range(-6.0..6.0));
            let shape = Shape::Circle {
                radius: rng.range(4.0..12.0),
            };
            let collider = if id < triggers as u64 {
                Collider::trigger(shape)
            } else {
                Collider::solid(shape)
            };
            (id, from + by * tick as f32, collider)
        }));
        Arc::new(world)
    }

    #[test]
    fn a_pool_s_workers_find_the_pairs_that_one_thread_finds() {
        for workers in [0, 1, 4] {
            let pool = JobPool::new(workers);
            let (mut alone, mut shared) = (Triggers::new(), Triggers::new());
            let (mut entered, mut exited) = (0, 0);
            for tick in 0..12 {
                let mut world = crowd(LEAST_SHARED, 700.0, tick);
                alone.update(&world);
                shared.update_with(&pool, &world);
                let what = format!("tick {tick}, {workers} workers");
                assert_eq!(shared.overlapping(), alone.overlapping(), "{what}");
                assert_eq!(shared.entered(), alone.entered(), "{what}");
                assert_eq!(shared.exited(), alone.exited(), "{what}");
                entered += alone.entered().len();
                exited += alone.exited().len();
                // The workers found them, and let the world go.
                assert_eq!(shared.found.len(), workers.min(1) * LEAST_SHARED, "{what}");
                assert!(Arc::get_mut(&mut world).is_some(), "{what}");
            }
            assert!(entered > 1_000 && exited > 1_000, "{entered}, {exited}");
            // Some overlap more than a pool's loop returns, and some fewer.
            let counts = || shared.found.iter().map(|found| found.count);
            if workers > 0 {
                assert!(counts().any(|count| count > MOST_FOUND));
                assert!(counts().any(|count| count > 0 && count < MOST_FOUND));
            }
        }
    }

    #[test]
    fn a_trigger_keeps_every_pair_at_and_past_the_most_a_loop_returns() {
        let zone = Collider::trigger(Shape::Circle { radius: 10.0 });
        let body = Collider::solid(Shape::Circle { radius: 1.0 });
        let pool = JobPool::new(1);
        for inside in [MOST_FOUND - 1, MOST_FOUND, MOST_FOUND + 1, 3 * MOST_FOUND] {
            let mut world = CollisionWorld::new();
            // Zones too far apart to meet, and all the bodies in the last.
            let place = |index: usize| Vec2::new(index as f32 * 50.0, 0.0);
            let zones = (0..LEAST_SHARED).map(|index| (index as u64, place(index), zone));
            let bodies = (0..inside)
                .map(|index| ((LEAST_SHARED + index) as u64, place(LEAST_SHARED - 1), body));
            world.rebuild(zones.chain(bodies));
            let mut triggers = Triggers::new();
            triggers.update_with(&pool, &Arc::new(world));
            let expected: Vec<TriggerPair> = (0..inside)
                .map(|index| pair(LEAST_SHARED as u64 - 1, (LEAST_SHARED + index) as u64))
                .collect();
            assert_eq!(triggers.entered(), expected);
            assert_eq!(triggers.found[LEAST_SHARED - 1].count, inside);
        }
    }

    #[test]
    fn a_few_triggers_do_not_wake_the_workers() {
        let pool = JobPool::new(2);
        let mut triggers = Triggers::new();
        let world = crowd(LEAST_SHARED - 1, 700.0, 0);
        triggers.update_with(&pool, &world);
        assert!(triggers.found.is_empty());
        let mut alone = Triggers::new();
        alone.update(&world);
        assert!(!alone.entered().is_empty());
        assert_eq!(triggers.entered(), alone.entered());
    }
}
