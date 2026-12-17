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

//! Steering in the facade (roadmap M15.6, ADR-0126): the [`Steering`]
//! component, which holds the velocity a game's AI wants for its entity,
//! the [`Dangers`] resource, the zones a game marks, and the engine's
//! system `nadir::steering`, which turns each wanted velocity aside from
//! the entity's neighbors and the dangers with nadir-collision's
//! [`avoid`], and writes it into the entity's [`Velocity`] for
//! `nadir::movement` to move it by.

use nadir_collision::{
    Agent, DEFAULT_HORIZON, Danger, LayerMask, MAX_NEIGHBORS, Neighbor, avoid, neighbors,
};
use nadir_core::Vec2;
use nadir_core::time::Tick;
use nadir_ecs::{Component, Entity, World};

use crate::{Collider, Collisions, Transform, Velocity};

/// An entity that steers: the velocity its AI wants, which the engine
/// turns aside from what is in its way and writes into its [`Velocity`],
/// each tick.
///
/// A game's system in the tick's `Gameplay` stage writes
/// [`desired`](Self::desired), with nadir-collision's behaviors
/// ([`seek`](nadir_collision::seek), [`arrive`](nadir_collision::arrive),
/// [`pursue`](nadir_collision::pursue) and the rest) or its own. Then
/// `nadir::steering`, first in the `Movement` stage, before
/// `nadir::movement`:
///
/// - finds the entity's neighbors in the [`Collisions`] world as the last
///   tick left it: at most eight solid colliders on a layer of
///   [`mask`](Self::mask), its own left out, nearest first
///   ([`neighbors`]);
/// - predicts each as moving on at the velocity its own `Steering` wants,
///   or else at its `Velocity`, or else standing still;
/// - chooses the velocity, at the desired speed, that best keeps a circle
///   of [`radius`](Self::radius) round the entity's center, its
///   [`Collider`]'s or else its position, clear of them and of the
///   [`Dangers`] within [`horizon`](Self::horizon) seconds ([`avoid`]);
/// - and writes it into the entity's `Velocity`, giving it one if it has
///   none.
///
/// It works out every entity's velocity before it writes any, so the order
/// of the entities does not matter. A `desired` of zero, or one that is not
/// finite, stops the entity. An entity with no [`Transform`] is left
/// alone. While the game is paused, nothing steers.
///
/// It is not reflected, so a prefab or a level cannot give it, and it is
/// never saved or hashed (ADR-0126): a game adds it in code, again after a
/// load. The `Velocity` it writes is hashed, so a replay checks it.
///
/// ```
/// use nadir::prelude::*;
/// use nadir::Steering;
/// use nadir::collision::seek;
///
/// /// Ships that head for the origin, round each other.
/// fn home(world: &World, _tick: &Tick) {
///     let transforms = world.read::<Transform>();
///     for (entity, steering) in world.write::<Steering>().iter_mut() {
///         if let Some(transform) = transforms.get(entity) {
///             steering.desired = seek(transform.position, Vec2::ZERO, 120.0);
///         }
///     }
/// }
///
/// let mut app = App::new(Config::default())
///     .add_fixed_system(FixedStage::Gameplay, "home", home);
/// app.world_mut()
///     .spawn()
///     .with(Transform::at(Vec2::new(300.0, 0.0)))
///     .with(Collider::solid(Shape::Circle { radius: 8.0 }))
///     .with(Steering::new(8.0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steering {
    /// The velocity the entity's AI wants this tick, in pixels a second.
    pub desired: Vec2,
    /// The radius of the circle round its center that it keeps clear, in
    /// pixels: its collider's, say, or a little more to keep its
    /// distance.
    pub radius: f32,
    /// The layers whose solid colliders it steers round. The [`Dangers`]
    /// it heeds are those on a layer of it too.
    pub mask: LayerMask,
    /// How far ahead it looks, in seconds: it turns from a meeting sooner
    /// than this, and the sooner, the more.
    pub horizon: f32,
}

impl Steering {
    /// An entity that keeps a circle of `radius` pixels clear, of every
    /// layer, looking [`DEFAULT_HORIZON`] seconds ahead, and wants to stand
    /// still until its AI says otherwise.
    pub const fn new(radius: f32) -> Self {
        Self {
            desired: Vec2::ZERO,
            radius,
            mask: LayerMask::ALL,
            horizon: DEFAULT_HORIZON,
        }
    }
}

impl Component for Steering {}

/// The danger zones a game marks, which every [`Steering`] entity keeps
/// out of, each by its weight: a resource the engine reads in
/// `nadir::steering` each tick, and never changes.
///
/// A [`Danger`] is a circle, which may move at a velocity, on a layer,
/// with a weight: 1 counts as much as a neighbor, more counts more, and 0
/// or less is not heeded. A game adds the zones it wants heeded this tick,
/// such as where a bomb will burst, and removes them when they are gone;
/// the engine neither moves them nor clears them. F4's debug drawing draws
/// them.
///
/// ```
/// use nadir::Dangers;
/// use nadir::collision::Danger;
/// use nadir::prelude::*;
///
/// fn mark_bombs(world: &World, _tick: &Tick) {
///     let mut dangers = world.resource_mut::<Dangers>();
///     dangers.clear();
///     // A blast of 40 px about to go off: keep well away.
///     dangers.add(Danger::new(Vec2::new(200.0, 120.0), 40.0, 2.0));
/// }
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dangers {
    zones: Vec<Danger>,
}

impl Dangers {
    /// No zones.
    pub const fn new() -> Self {
        Self { zones: Vec::new() }
    }

    /// Adds a zone.
    pub fn add(&mut self, danger: Danger) {
        self.zones.push(danger);
    }

    /// Removes every zone. The space for them is kept.
    pub fn clear(&mut self) {
        self.zones.clear();
    }

    /// Keeps only the zones for which `keep` is true, in their order.
    pub fn retain(&mut self, keep: impl FnMut(&Danger) -> bool) {
        self.zones.retain(keep);
    }

    /// The zones, in the order they were added.
    pub fn as_slice(&self) -> &[Danger] {
        &self.zones
    }
}

/// `nadir::steering`'s buffers, kept from tick to tick so that a steady
/// tick allocates nothing.
#[derive(Default)]
pub(crate) struct SteeringScratch {
    /// The colliders [`neighbors`] found for one entity.
    found: Vec<u32>,
    /// Those colliders as neighbors.
    near: Vec<Neighbor>,
    /// Each entity's chosen velocity, written after all are chosen.
    chosen: Vec<(Entity, Vec2)>,
}

/// The center an entity steers from: its [`Collider`]'s, or else its
/// position.
pub(crate) fn center(transform: &Transform, collider: Option<&Collider>) -> Vec2 {
    collider.map_or(transform.position, |collider| {
        collider.0.center(transform.position)
    })
}

/// `nadir::steering`, first in the tick's `Movement` stage: writes into
/// the [`Velocity`] of each entity with a [`Steering`] the velocity its
/// AI wants, turned aside from its neighbors and the [`Dangers`].
pub(crate) fn steering(world: &World, _tick: &Tick) {
    let steerings = world.read::<Steering>();
    if steerings.is_empty() {
        return;
    }
    let collisions = world.resource::<Collisions>();
    let dangers = world.resource::<Dangers>();
    let transforms = world.read::<Transform>();
    let colliders = world.read::<Collider>();
    let mut velocities = world.write::<Velocity>();
    let mut scratch = world.resource_mut::<SteeringScratch>();
    let SteeringScratch {
        found,
        near,
        chosen,
    } = &mut *scratch;
    let space = collisions.world();
    // Room for the most there can be, so that a steady tick allocates
    // nothing however close the crowd comes.
    found.clear();
    found.reserve(space.len());
    near.clear();
    near.reserve(MAX_NEIGHBORS);
    chosen.clear();
    chosen.reserve(steerings.len());
    for (entity, steering) in steerings.iter() {
        let Some(transform) = transforms.get(entity) else {
            continue;
        };
        let mut agent = Agent::new(center(transform, colliders.get(entity)), steering.radius);
        agent.velocity = velocities
            .get(entity)
            .map_or(Vec2::ZERO, |velocity| velocity.0);
        agent.horizon = steering.horizon;
        agent.mask = steering.mask;
        let own = collisions.index(entity);
        neighbors(space, &agent, steering.desired, own, found);
        near.clear();
        for &index in found.iter() {
            let other = collisions.entity(index);
            // Despawned since the last tick's rebuild.
            if !world.is_alive(other) {
                continue;
            }
            let velocity = match steerings.get(other) {
                Some(steering) => steering.desired,
                None => velocities
                    .get(other)
                    .map_or(Vec2::ZERO, |velocity| velocity.0),
            };
            near.push(Neighbor::of(space, index, velocity));
        }
        let velocity = avoid(&agent, steering.desired, near, dangers.as_slice());
        chosen.push((entity, velocity));
    }
    for &(entity, velocity) in chosen.iter() {
        match velocities.get_mut(entity) {
            Some(written) => written.0 = velocity,
            None => {
                velocities.insert(entity, Velocity(velocity));
            }
        }
    }
}

#[cfg(test)]
mod tests;
