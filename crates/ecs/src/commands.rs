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

//! [`Commands`]: structural changes, deferred until the schedule applies
//! them.

use std::any::{Any, TypeId};
use std::collections::VecDeque;

use nadir_core::FastHashMap;

use crate::lock::{Lock, ResMut};
use crate::system::current_queue;
use crate::world::race;
use crate::{Component, Entity, World};

/// A structural change that commands queued.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// The oldest insert of this component type in the same queue.
    Insert(TypeId),
    Remove(TypeId, Entity),
    Despawn(Entity),
}

/// The inserts of one component type that a queue holds, the oldest first.
pub(crate) type Inserts<T> = VecDeque<(Entity, T)>;

/// Structural changes not yet made, in the order they were queued: the
/// world's own, or those of one system that the parallel schedule runs.
#[derive(Default)]
pub(crate) struct Queue {
    pub(crate) ops: Vec<Op>,
    /// The [`Inserts`] of each component type that has had any.
    pub(crate) inserts: FastHashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

/// A system's structural changes: spawning and despawning entities, and
/// adding and removing components. They are made in the order they were
/// queued when the world applies them ([`World::apply_commands`]), which
/// the schedule does after each tick and after the frame, never while
/// systems iterate.
///
/// ```
/// use nadir_ecs::{Component, World};
///
/// struct Position(f32);
/// impl Component for Position {}
///
/// let mut world = World::new();
/// world.register::<Position>();
/// let mut commands = world.commands();
/// let shot = commands.spawn().with(Position(4.0)).id();
/// // The entity exists at once; its components come with the commands.
/// assert!(world.is_alive(shot) && world.read::<Position>().get(shot).is_none());
/// world.apply_commands();
/// assert_eq!(world.read::<Position>().get(shot).map(|p| p.0), Some(4.0));
/// ```
///
/// The queues are reused, so a steady stream of commands allocates nothing
/// once they have grown. Under the parallel schedule
/// ([`Schedule::set_workers`](crate::Schedule::set_workers)) each system
/// queues its commands apart, and they are made in the systems' order.
pub struct Commands<'w> {
    world: &'w World,
    /// The world's own queue, or the running system's.
    queue: &'w Lock<Queue>,
}

impl<'w> Commands<'w> {
    pub(crate) fn new(world: &'w World) -> Self {
        Self {
            world,
            queue: world.queue(current_queue(world)),
        }
    }

    fn lock(&self) -> ResMut<'w, Queue> {
        self.queue
            .write()
            .unwrap_or_else(|| race("a command is being queued"))
    }

    /// Spawns an entity, to add components to. The entity is alive at once;
    /// its components are added when the commands are applied.
    ///
    /// # Panics
    ///
    /// If the running system was added with an [`Access`](crate::Access)
    /// that does not say it spawns.
    pub fn spawn(&mut self) -> EntityCommands<'w> {
        let entity = self.world.reserve();
        self.entity(entity)
    }

    /// The commands of `entity`, to add or remove its components.
    pub fn entity(&mut self, entity: Entity) -> EntityCommands<'w> {
        let commands = Commands {
            world: self.world,
            queue: self.queue,
        };
        EntityCommands { commands, entity }
    }

    /// Gives `entity` the component `value`, or replaces the one it has. If
    /// the entity is despawned first, nothing happens.
    ///
    /// # Panics
    ///
    /// If `T` is not registered.
    pub fn insert<T: Component>(&mut self, entity: Entity, value: T) {
        let type_id = TypeId::of::<T>();
        let mut queue = self.lock();
        let Queue { ops, inserts } = &mut *queue;
        inserts
            .entry(type_id)
            .or_insert_with(|| {
                // Panics if the type is not registered. A world's types stay
                // registered, so the first insert's check does for the rest.
                self.world.storage::<T>();
                Box::new(Inserts::<T>::new())
            })
            .downcast_mut::<Inserts<T>>()
            .expect("inserts are kept under their own type")
            .push_back((entity, value));
        ops.push(Op::Insert(type_id));
    }

    /// Takes `entity`'s component of type `T` away, if it has one.
    ///
    /// # Panics
    ///
    /// If `T` is not registered.
    pub fn remove<T: Component>(&mut self, entity: Entity) {
        self.world.storage::<T>();
        self.lock().ops.push(Op::Remove(TypeId::of::<T>(), entity));
    }

    /// Despawns `entity`, with all its components. Despawning a dead entity
    /// does nothing.
    pub fn despawn(&mut self, entity: Entity) {
        self.lock().ops.push(Op::Despawn(entity));
    }
}

/// The commands of one entity: [`Commands::spawn`] and [`Commands::entity`].
pub struct EntityCommands<'w> {
    commands: Commands<'w>,
    entity: Entity,
}

impl EntityCommands<'_> {
    /// Gives the entity the component `value`, as [`Commands::insert`].
    pub fn with<T: Component>(mut self, value: T) -> Self {
        self.commands.insert(self.entity, value);
        self
    }

    /// Takes the entity's component of type `T` away, as
    /// [`Commands::remove`].
    pub fn without<T: Component>(mut self) -> Self {
        self.commands.remove::<T>(self.entity);
        self
    }

    /// The entity.
    pub fn id(&self) -> Entity {
        self.entity
    }
}
