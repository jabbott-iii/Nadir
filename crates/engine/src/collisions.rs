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
//! queries, the tile grid of each group, and the trigger events.

use std::mem;
use std::sync::Arc;

use nadir_collision::{CollisionWorld, Contact, TileGrid, TriggerPair, Triggers, move_and_slide};
use nadir_core::Vec2;
use nadir_core::jobs::JobPool;
use nadir_core::log::warn;
use nadir_ecs::{Entity, Events, SparseSet, World};

use crate::{Collider, EntityGroups, Group, Groups, Hull, TimeScale, Transform, Velocity};

/// A collider began to overlap a trigger, in this tick. The system
/// `nadir::triggers` sends it, in the tick stage `PostMovement`.
///
/// While one of the two is alive in a stopped group ([`Groups`]), it waits:
/// it is sent once both run, if they overlap then. It isn't sent again for two
/// that overlapped as the group of one stopped, and still do once both run.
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
///
/// While one of the two is alive in a stopped group ([`Groups`]), it waits:
/// it is sent once both run, if they don't overlap any more.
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
/// that the engine rebuilds each tick, in the system `nadir::movement`. The
/// entities of a stopped group ([`Groups`]) are left out of it.
///
/// Systems query it through [`Collisions::world`], whose answers are
/// collider indices: [`Collisions::entity`] turns them into entities,
/// [`Collisions::part`] into the part of the entity each is, and
/// [`Collisions::index`] an entity into the index to `ignore` in a cast.
///
/// The tile grid is set here too. Each group can have one of its own, as its
/// level gives it ([`Collisions::set_group_grid`]), and one is in use at a
/// time: that of the lowest-numbered group that runs and has one. So a
/// battle fought while the map's group is stopped has the arena's walls, and
/// not the map's. Two groups that run at once can't both have walls, and the
/// log warns when both have a grid.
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
///   with `World::is_alive`. A group stopped or started since the last tick
///   is out of it, or in it, before the game's first system of the tick. An
///   entity that the game moves to or from a stopped group ([`Group`]) is out
///   of it, or in it, from `nadir::movement` on.
pub struct Collisions {
    /// Behind an `Arc` for the job pool's workers, which read it while they
    /// share a loop and drop their hold of it before the loop ends.
    world: Arc<CollisionWorld>,
    /// Each collider's entity, by index: `[0]` for the last rebuild, `[1]`
    /// for the last one before it whose triggers were searched, which the
    /// exits of that search's pairs are looked up in.
    entities: [Vec<Entity>; 2],
    /// Each entity's collider index, by the entity's index, for the same
    /// two rebuilds. A slot may be stale: it counts only when `entities`
    /// gives back the same entity.
    slots: [Vec<u32>; 2],
    /// Each collider's part of its entity, by index, for the last rebuild:
    /// 0 for its `Collider`, `n` for its `Hull`'s `n`th part.
    parts: Vec<u32>,
    /// The groups that were stopped at the last rebuild, whose colliders it
    /// left out.
    stopped: Vec<Group>,
    grids: Grids,
    triggers: Triggers,
    /// Whether the last rebuild's triggers were searched.
    searched: bool,
    /// The changes of pairs that the game has not heard of, as one of the two
    /// sleeps, in order of the pairs' ids. A pair has one at most: the next
    /// undoes it.
    held: Vec<Held>,
    /// What the last move touched. Nothing reads it yet.
    contacts: Vec<Contact>,
}

/// A change that waits to be sent.
#[derive(Clone, Copy, Debug)]
struct Held {
    pair: Pair,
    change: Change,
}

/// A trigger, and the entity that it detects.
type Pair = (Entity, Entity);

/// What a pair does: an event each.
#[derive(Clone, Copy, Debug)]
enum Change {
    /// It began: [`TriggerEnter`].
    Begins,
    /// It ended: [`TriggerExit`].
    Ends,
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
            stopped: Vec::new(),
            grids: Grids::new(),
            triggers: Triggers::new(),
            searched: false,
            held: Vec::new(),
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

    /// The tile grid in use: in a game without groups, the only one.
    pub fn grid(&self) -> &TileGrid {
        self.world.grid()
    }

    /// The tile grid in use, to change tiles. What changes stays with its
    /// group's grid while another's is in use.
    pub fn grid_mut(&mut self) -> &mut TileGrid {
        alone(&mut self.world).grid_mut()
    }

    /// Replaces the tile grid of the main group, [`Group::MAIN`]: in a game
    /// without groups, the only one.
    pub fn set_grid(&mut self, grid: TileGrid) {
        self.set_group_grid(Group::MAIN, grid);
    }

    /// Replaces the tile grid of `group`, whether or not it is the one in
    /// use, for a group whose walls come from the game's code. A grid of no
    /// cells is none. [`load_level_into`](crate::load_level_into) gives a
    /// group its level's grid.
    pub fn set_group_grid(&mut self, group: Group, grid: TileGrid) {
        self.grids.set(alone(&mut self.world), group, grid);
    }

    /// Puts the grid in use that `groups` asks for: for a change between
    /// ticks, before `nadir::groups` has seen it.
    pub(crate) fn choose_grid(&mut self, groups: &Groups) {
        self.grids.follow(alone(&mut self.world), groups.stopped());
    }

    /// Warns if two groups that run have a grid each, once for the same two.
    pub(crate) fn warn_of_grids(&mut self) {
        self.grids.warn();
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

    /// Whether the groups stopped are those of the last rebuild, and those
    /// that the grid in use was chosen by.
    pub(crate) fn follows(&self, groups: &EntityGroups<'_>) -> bool {
        let stopped = groups.groups().stopped();
        self.stopped == stopped && self.grids.stopped == stopped
    }

    /// Replaces the colliders with those of the entities of the groups that
    /// run that have a `Transform` and a `Collider`, a `Hull` or both, each at
    /// its entity's position and turned by its rotation, and puts the grid of
    /// those groups in use.
    pub(crate) fn rebuild(
        &mut self,
        groups: &EntityGroups<'_>,
        colliders: &SparseSet<Collider>,
        hulls: &SparseSet<Hull>,
        transforms: &SparseSet<Transform>,
    ) {
        if !self.follows(groups) {
            self.stopped.clear();
            self.stopped.extend_from_slice(groups.groups().stopped());
            self.choose_grid(groups.groups());
        }
        if mem::take(&mut self.searched) {
            self.entities.swap(0, 1);
            self.slots.swap(0, 1);
        }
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
                if !groups.is_running(entity) {
                    return None;
                }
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
    ///
    /// While one of a pair sleeps ([`Collisions::sleeps`]), what the pair does
    /// is held. Its next change undoes that, as when a group that stopped with
    /// one in the other's trigger runs again, and the game hears of neither.
    pub(crate) fn update_triggers(
        &mut self,
        world: &World,
        groups: &EntityGroups<'_>,
        pool: &JobPool,
        enter: &mut Events<TriggerEnter>,
        exit: &mut Events<TriggerExit>,
    ) {
        self.triggers.update_with(pool, &self.world);
        self.searched = true;
        let mut held = mem::take(&mut self.held);
        let waits = |(trigger, other): Pair| {
            let sleeps = |entity| self.sleeps(world, groups, entity);
            sleeps(trigger) || sleeps(other)
        };
        let mut send = |(trigger, other): Pair, change| match change {
            Change::Begins => enter.send(TriggerEnter { trigger, other }),
            Change::Ends => exit.send(TriggerExit { trigger, other }),
        };
        for (pair, change) in self.changes() {
            match held.binary_search_by_key(&ids(pair), |held| ids(held.pair)) {
                Ok(undone) => {
                    held.remove(undone);
                }
                Err(at) if waits(pair) => held.insert(at, Held { pair, change }),
                Err(_) => send(pair, change),
            }
        }
        held.retain(|&Held { pair, change }| {
            let waits = waits(pair);
            if !waits {
                send(pair, change);
            }
            waits
        });
        self.held = held;
    }

    /// Whether `entity` is alive, and out of the time of the entities that
    /// run: in a stopped group, or only just out of one, so that the last
    /// rebuild left it out and the next one brings it back.
    fn sleeps(&self, world: &World, groups: &EntityGroups<'_>, entity: Entity) -> bool {
        let is_back_next = || {
            !self.stopped.is_empty() && self.index(entity).is_none() && has_collider(world, entity)
        };
        world.is_alive(entity) && (!groups.is_running(entity) || is_back_next())
    }

    /// The pairs that began, by the last search of the triggers, and then
    /// those that ended.
    fn changes(&self) -> impl Iterator<Item = (Pair, Change)> {
        let began = self.triggers.entered().iter();
        let began = began.map(|pair| (self.resolve_pair(0, pair), Change::Begins));
        // These were found among the colliders of the rebuild whose triggers
        // were searched before.
        let ended = self.triggers.exited().iter();
        let ended = ended.map(|pair| (self.resolve_pair(1, pair), Change::Ends));
        let all = began.chain(ended);
        all.filter_map(|(pair, change)| Some((pair?, change)))
    }

    /// The trigger and the other entity of `pair`, found in rebuild `which`.
    fn resolve_pair(&self, which: usize, pair: &TriggerPair) -> Option<Pair> {
        self.resolve(which, pair.trigger)
            .zip(self.resolve(which, pair.other))
    }

    /// The entity whose collider had `id` in rebuild `which`: 0 for the
    /// last, 1 for the one searched before it.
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

/// Whether a rebuild gives `entity` a collider, if its group runs.
fn has_collider(world: &World, entity: Entity) -> bool {
    let has_parts = |hull: &Hull| !hull.parts().is_empty();
    world.read::<Transform>().contains(entity)
        && (world.read::<Collider>().contains(entity)
            || world.read::<Hull>().get(entity).is_some_and(has_parts))
}

/// The tile grids of the groups.
#[derive(Debug)]
struct Grids {
    /// The group whose grid the collision world has. That grid is empty if no
    /// group that runs has one.
    in_use: Group,
    /// The grids of the other groups that have one, in order of their groups.
    idle: Vec<(Group, TileGrid)>,
    /// The stopped groups, in order, that the one in use was chosen by. A
    /// level that loads or goes between ticks has it chosen by other groups
    /// than the last rebuild's.
    stopped: Vec<Group>,
    /// The two groups that [`Grids::warn`] last warned of.
    warned: Option<(Group, Group)>,
}

impl Grids {
    /// The main group's in use.
    fn new() -> Self {
        Self {
            in_use: Group::MAIN,
            idle: Vec::new(),
            stopped: Vec::new(),
            warned: None,
        }
    }

    /// Gives `group` the grid `grid`. `world` has the one in use, which may be
    /// another after it.
    fn set(&mut self, world: &mut CollisionWorld, group: Group, grid: TileGrid) {
        if group == self.in_use {
            world.set_grid(grid);
        } else {
            let at = self.idle.binary_search_by_key(&group, |(group, _)| *group);
            match (at, is_empty(&grid)) {
                (Ok(at), false) => self.idle[at].1 = grid,
                (Ok(at), true) => {
                    self.idle.remove(at);
                }
                (Err(at), false) => self.idle.insert(at, (group, grid)),
                (Err(_), true) => {}
            }
        }
        self.choose(world);
    }

    /// Puts the grid in use, in `world`, that the groups ask for while
    /// `stopped` are the stopped ones.
    fn follow(&mut self, world: &mut CollisionWorld, stopped: &[Group]) {
        if self.stopped != stopped {
            self.stopped.clear();
            self.stopped.extend_from_slice(stopped);
            self.choose(world);
        }
    }

    /// Puts the grid of the first group that has one and isn't stopped into
    /// `world`, in place of the one in use, which its group keeps.
    fn choose(&mut self, world: &mut CollisionWorld) {
        let was = self.in_use;
        let grid = mem::replace(world.grid_mut(), TileGrid::empty());
        if !is_empty(&grid) {
            let at = self.idle.partition_point(|(group, _)| *group < was);
            self.idle.insert(at, (was, grid));
        }
        let first = running(&self.idle, &self.stopped).next();
        self.in_use = match first {
            Some(at) => {
                let (group, grid) = self.idle.remove(at);
                world.set_grid(grid);
                group
            }
            // None has one: a grid set now is that of the first that runs.
            None => (0..=u16::MAX)
                .map(Group)
                .find(|group| self.stopped.binary_search(group).is_err())
                .unwrap_or(Group::MAIN),
        };
    }

    /// Warns if a group that isn't stopped has a grid beside the one in use,
    /// which it can't have at the same time.
    fn warn(&mut self) {
        let Some(at) = running(&self.idle, &self.stopped).next() else {
            return;
        };
        let two = (self.in_use, self.idle[at].0);
        if self.warned.replace(two) != Some(two) {
            warn!(
                "groups {} and {} both run, and each has a tile grid: collisions and paths use \
                 group {}'s alone, so the other has no walls until it is stopped",
                two.0.0, two.1.0, two.0.0
            );
        }
    }
}

/// The places in `grids` of the groups that aren't in `stopped`.
fn running(grids: &[(Group, TileGrid)], stopped: &[Group]) -> impl Iterator<Item = usize> {
    grids
        .iter()
        .enumerate()
        .filter(|(_, (group, _))| stopped.binary_search(group).is_err())
        .map(|(at, _)| at)
}

/// Whether `grid` has no cells: it is no grid.
fn is_empty(grid: &TileGrid) -> bool {
    grid.width() == 0 || grid.height() == 0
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

/// The ids of the colliders of a trigger and the entity it detects.
fn ids((trigger, other): Pair) -> (u64, u64) {
    (bits(trigger), bits(other))
}
