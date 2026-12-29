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

//! [`Collisions`]: the entities' colliders, for movement, triggers and
//! queries, and the trigger events.

use std::sync::Arc;

use nadir_collision::{CollisionWorld, Contact, TileGrid, Triggers, move_and_slide};
use nadir_core::Vec2;
use nadir_core::jobs::JobPool;
use nadir_ecs::{Entity, Events, SparseSet};

use crate::{Collider, Hull, TimeScale, Transform, Velocity};

/// A collider began to overlap a trigger, in this tick. The system
/// `nadir::triggers` sends it, in the tick stage `PostMovement`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerEnter {
    /// The entity with the trigger.
    pub trigger: Entity,
    /// The entity whose collider it detects.
    pub other: Entity,
}

/// A collider stopped overlapping a trigger, in this tick, or one of the
/// two left: lost its collider or its `Transform`, or was despawned. The
/// system `nadir::triggers` sends it, in the tick stage `PostMovement`.
/// Either entity may be dead by then: check with `World::is_alive`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TriggerExit {
    /// The entity with the trigger.
    pub trigger: Entity,
    /// The entity whose collider it detected.
    pub other: Entity,
}

/// A slot of no collider.
const NONE: u32 = u32::MAX;

/// The colliders of the entities that have a [`Transform`] and a
/// [`Collider`], a [`Hull`] or both, in a [`CollisionWorld`]: a resource
/// that the engine rebuilds each tick, in the system `nadir::movement`.
///
/// Systems query it through [`Collisions::world`], whose answers are
/// collider indices: [`Collisions::entity`] turns them into entities,
/// [`Collisions::part`] into the part of the entity each is, and
/// [`Collisions::index`] an entity into the index to `ignore` in a cast.
/// The tile grid is set here too.
///
/// Each entity's colliders have the entity's id, so the world takes them
/// for one body (ADR-0117): its `Collider`, part 0, then its `Hull`'s parts,
/// 1 and up, at the indices after it. Each is turned by its entity's
/// [`Transform::rotation`] as it was at the rebuild: a polygon turns about
/// its center, the entity's position plus its offset, which does not turn,
/// and a box stays aligned with the axes. A hit's `point` (a
/// [`SweepHit`](nadir_collision::SweepHit)'s) is in world pixels:
/// `(point - position).rotate(-rotation)`, with the entity's `Transform`,
/// gives it in the entity's own coordinates, where a part with no offset
/// has its points.
///
/// What it holds during a tick:
///
/// - From `nadir::movement` on, the colliders of this tick, each moved as
///   its entity moved.
/// - `nadir::triggers` copies every collider's position from its
///   `Transform` before it looks for overlaps, so a system that moves an
///   entity in `Movement` after the engine's movement, or in
///   `PostMovement` before `nadir::triggers`, moves its collider too.
/// - After that, and until the next tick's `nadir::movement` (in the
///   `Input` and `Gameplay` stages, and in frames), it is as the last
///   tick left it. An entity despawned since still answers, and one
///   spawned since is missing: check what [`Collisions::entity`] gives
///   with `World::is_alive`.
pub struct Collisions {
    /// Behind an `Arc` for the job pool's workers, which read it while they
    /// share a loop and drop their hold of it before the loop ends.
    world: Arc<CollisionWorld>,
    /// Each collider's entity, by index: `[0]` for the last rebuild, `[1]`
    /// for the one before, which the exits of the last tick's pairs are
    /// looked up in.
    entities: [Vec<Entity>; 2],
    /// Each entity's collider index, by the entity's index, for the same
    /// two rebuilds. A slot may be stale: it counts only when `entities`
    /// gives back the same entity.
    slots: [Vec<u32>; 2],
    /// Each collider's part of its entity, by index, for the last rebuild:
    /// 0 for its `Collider`, `n` for its `Hull`'s `n`th part.
    parts: Vec<u32>,
    triggers: Triggers,
    /// What the last move touched. Nothing reads it yet.
    contacts: Vec<Contact>,
}

impl Collisions {
    /// No colliders and an empty tile grid, hashing in cells of
    /// [`CollisionWorld::DEFAULT_CELL_SIZE`].
    pub fn new() -> Self {
        Self::with_world(CollisionWorld::new())
    }

    /// No colliders and an empty tile grid, hashing in cells of
    /// `cell_size` pixels: use at least twice the size of a typical
    /// collider. Insert it as a resource to replace the engine's.
    ///
    /// # Panics
    ///
    /// If `cell_size` is not a finite number above 0.
    pub fn with_cell_size(cell_size: f32) -> Self {
        Self::with_world(CollisionWorld::with_cell_size(cell_size))
    }

    fn with_world(world: CollisionWorld) -> Self {
        Self {
            world: Arc::new(world),
            entities: [Vec::new(), Vec::new()],
            slots: [Vec::new(), Vec::new()],
            parts: Vec::new(),
            triggers: Triggers::new(),
            contacts: Vec::new(),
        }
    }

    /// The collision world, for queries and casts.
    pub fn world(&self) -> &CollisionWorld {
        &self.world
    }

    /// The collision world, for a loop that the job pool shares. The loop
    /// must drop it before it ends: the world can change again only then.
    pub(crate) fn shared(&self) -> Arc<CollisionWorld> {
        Arc::clone(&self.world)
    }

    /// The tile grid.
    pub fn grid(&self) -> &TileGrid {
        self.world.grid()
    }

    /// The tile grid, to change tiles.
    pub fn grid_mut(&mut self) -> &mut TileGrid {
        alone(&mut self.world).grid_mut()
    }

    /// Replaces the tile grid.
    pub fn set_grid(&mut self, grid: TileGrid) {
        alone(&mut self.world).set_grid(grid);
    }

    /// The entity of collider `index`, as of the last rebuild. It may have
    /// been despawned since (see [`Collisions`]).
    ///
    /// # Panics
    ///
    /// If there is no collider `index`.
    pub fn entity(&self, index: u32) -> Entity {
        match self.entities[0].get(index as usize) {
            Some(&entity) => entity,
            None => panic!(
                "there is no collider {index}: the world has {}",
                self.entities[0].len()
            ),
        }
    }

    /// The part of its entity that collider `index` is, as of the last
    /// rebuild: 0 for the entity's [`Collider`], and `n` for the `n`th part
    /// of its [`Hull`], `parts()[n - 1]` (ADR-0117).
    ///
    /// # Panics
    ///
    /// If there is no collider `index`.
    pub fn part(&self, index: u32) -> u32 {
        match self.parts.get(index as usize) {
            Some(&part) => part,
            None => panic!(
                "there is no collider {index}: the world has {}",
                self.parts.len()
            ),
        }
    }

    /// The index of `entity`'s first collider as of the last rebuild: its
    /// [`Collider`]'s, or else its [`Hull`]'s first part's. Its other parts
    /// follow it, at the next indices, and a cast or a search that ignores
    /// it ignores them all. `None` if it had no collider then.
    pub fn index(&self, entity: Entity) -> Option<u32> {
        let index = *self.slots[0].get(entity.index() as usize)?;
        (self.entities[0].get(index as usize) == Some(&entity)).then_some(index)
    }

    /// Replaces the colliders with those of the entities that have a
    /// `Transform` and a `Collider`, a `Hull` or both, each at its entity's
    /// position and turned by its rotation.
    pub(crate) fn rebuild(
        &mut self,
        colliders: &SparseSet<Collider>,
        hulls: &SparseSet<Hull>,
        transforms: &SparseSet<Transform>,
    ) {
        self.entities.swap(0, 1);
        self.slots.swap(0, 1);
        let entities = &mut self.entities[0];
        let slots = &mut self.slots[0];
        let parts = &mut self.parts;
        entities.clear();
        parts.clear();
        // In the colliders' order, which their insert and remove history
        // fixes: the order the movers move in. Then the hulls of entities
        // with no collider, in the hulls' order.
        let with_collider = colliders
            .iter()
            .map(|(entity, collider)| (entity, Some(collider), hulls.get(entity)));
        let hulls_alone = hulls
            .iter()
            .filter(|&(entity, _)| !colliders.contains(entity))
            .map(|(entity, hull)| (entity, None, Some(hull)));
        let bodies = with_collider
            .chain(hulls_alone)
            .filter_map(|(entity, collider, hull)| {
                let transform = *transforms.get(entity)?;
                let own = collider.map(|collider| (0, collider));
                let hull = hull.map_or(&[][..], Hull::parts);
                let colliders = own.into_iter().chain((1..).zip(hull));
                Some(colliders.map(move |(part, collider)| (entity, transform, part, collider.0)))
            })
            .flatten();
        let colliders = bodies.map(|(entity, transform, part, collider)| {
            // An entity's colliders come one after another: its slot is the
            // first's.
            if entities.last() != Some(&entity) {
                let at = entity.index() as usize;
                if slots.len() <= at {
                    slots.resize(at + 1, NONE);
                }
                slots[at] = u32::try_from(entities.len()).unwrap_or(NONE);
            }
            entities.push(entity);
            parts.push(part);
            (
                bits(entity),
                transform.position,
                transform.rotation,
                collider,
            )
        });
        alone(&mut self.world).rebuild_turned(colliders);
    }

    /// Moves every entity with a `Velocity` and a `Collider` by its
    /// velocity for `dt` seconds of its own time (`scales`), its `Collider`
    /// sliding along what it meets, in index order: each sees where the ones
    /// before it went, its `Hull`'s parts too. Writes their `Transform`s.
    pub(crate) fn move_colliders(
        &mut self,
        velocities: &SparseSet<Velocity>,
        scales: &SparseSet<TimeScale>,
        transforms: &mut SparseSet<Transform>,
        dt: f32,
    ) {
        // Not shared by the job pool: each move reads where the ones before
        // it went, so its result depends on theirs.
        let world = alone(&mut self.world);
        for (index, &entity) in (0u32..).zip(&self.entities[0]) {
            // Only the `Collider` moves its entity.
            if self.parts[index as usize] != 0 {
                continue;
            }
            let Some(velocity) = velocities.get(entity) else {
                continue;
            };
            let delta = velocity.0 * (dt * TimeScale::of(scales, entity));
            let Some(transform) = transforms.get_mut(entity) else {
                continue;
            };
            if delta == Vec2::ZERO {
                continue;
            }
            let end = move_and_slide(world, index, transform.position, delta, &mut self.contacts);
            follow(world, &self.entities[0], index, end);
            transform.position = end;
        }
    }

    /// Moves the colliders of the entity whose first collider is `first`
    /// to `position`: its `Hull`'s parts follow an entity that moves freely,
    /// with no `Collider`.
    pub(crate) fn follow(&mut self, first: u32, position: Vec2) {
        follow(alone(&mut self.world), &self.entities[0], first, position);
    }

    /// Moves every collider to its entity's position, where they differ.
    pub(crate) fn sync(&mut self, transforms: &SparseSet<Transform>) {
        let world = alone(&mut self.world);
        for (index, &entity) in (0u32..).zip(&self.entities[0]) {
            if let Some(transform) = transforms.get(entity)
                && world.position(index) != transform.position
            {
                world.set_position(index, transform.position);
            }
        }
    }

    /// Finds the trigger pairs that began and ended since the last call,
    /// and sends them as events. The workers of `pool` share the triggers'
    /// searches if there are many.
    pub(crate) fn update_triggers(
        &mut self,
        pool: &JobPool,
        enter: &mut Events<TriggerEnter>,
        exit: &mut Events<TriggerExit>,
    ) {
        self.triggers.update_with(pool, &self.world);
        for pair in self.triggers.entered() {
            if let (Some(trigger), Some(other)) =
                (self.resolve(0, pair.trigger), self.resolve(0, pair.other))
            {
                enter.send(TriggerEnter { trigger, other });
            }
        }
        // The pairs that ended were found among the last rebuild's
        // colliders.
        for pair in self.triggers.exited() {
            if let (Some(trigger), Some(other)) =
                (self.resolve(1, pair.trigger), self.resolve(1, pair.other))
            {
                exit.send(TriggerExit { trigger, other });
            }
        }
    }

    /// The entity whose collider had `id` in rebuild `which`: 0 for the
    /// last, 1 for the one before.
    fn resolve(&self, which: usize, id: u64) -> Option<Entity> {
        // The low half of an id is its entity's index.
        let index = *self.slots[which].get(id as u32 as usize)?;
        let entity = *self.entities[which].get(index as usize)?;
        // In a tick, a pair's ids come from the rebuild it is looked up in,
        // which wrote this slot for this very entity. A `Collisions` put in
        // mid-tick, between the movement and the triggers, breaks that:
        // its pair is dropped rather than given to the wrong entity.
        (bits(entity) == id).then_some(entity)
    }
}

impl Default for Collisions {
    fn default() -> Self {
        Self::new()
    }
}

/// The collision world, to change.
fn alone(world: &mut Arc<CollisionWorld>) -> &mut CollisionWorld {
    Arc::get_mut(world).expect("a loop drops its hold of the world before it ends")
}

/// Moves collider `first`, and the colliders after it of the same entity,
/// to `position`, where they are elsewhere.
fn follow(world: &mut CollisionWorld, entities: &[Entity], first: u32, position: Vec2) {
    let Some(&entity) = entities.get(first as usize) else {
        return;
    };
    let same = entities[first as usize..]
        .iter()
        .take_while(|&&other| other == entity);
    for (index, _) in (first..).zip(same) {
        if world.position(index) != position {
            world.set_position(index, position);
        }
    }
}

/// A collider's id: its entity's generation and index, which tell it from
/// every other entity there ever was.
fn bits(entity: Entity) -> u64 {
    (u64::from(entity.generation().get()) << 32) | u64::from(entity.index())
}
