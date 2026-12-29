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

//! [`World`]: the entities, their components by type, and the resources.

use std::any::{Any, TypeId, type_name};
use std::mem;
use std::sync::atomic::{AtomicBool, Ordering};

use nadir_core::log::debug;
use nadir_core::{FastHashMap, GenArena};

use crate::access::Kind;
use crate::commands::{Inserts, Op, Queue};
use crate::events::EventClears;
use crate::lock::{Lock, Res, ResMut};
use crate::system::{self, current_system};
use crate::{Access, Commands, Entity, SparseSet};

/// A type that entities can have as a component. Implement it for each
/// component type, and register the type with [`World::register`] before
/// using it:
///
/// ```
/// use nadir_ecs::{Component, World};
///
/// struct Health(i32);
/// impl Component for Health {}
///
/// let mut world = World::new();
/// world.register::<Health>();
/// let player = world.spawn().with(Health(10)).id();
/// assert_eq!(world.read::<Health>().get(player).map(|h| h.0), Some(10));
/// ```
///
/// A component is `Send` and `Sync`, so that threads can share the world.
/// One that holds an `Rc` or a `Cell` doesn't compile: hold an `Arc`, an
/// atomic or a `Mutex` instead.
pub trait Component: Send + Sync + 'static {}

/// The components of type `T`, borrowed to read: [`World::read`].
pub type Read<'a, T> = Res<'a, SparseSet<T>>;
/// The components of type `T`, borrowed to change: [`World::write`].
pub type Write<'a, T> = ResMut<'a, SparseSet<T>>;

/// One component type's storage.
pub(crate) struct Storage<T> {
    set: Lock<SparseSet<T>>,
}

/// A [`Storage`] of any type, for what the world does to every storage.
trait ErasedStorage: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    /// Takes `entity`'s component away, if it has one.
    fn remove(&mut self, entity: Entity);
    /// Makes the oldest of `inserts`, a queue's [`Inserts`] of its type, if
    /// its entity is alive.
    fn apply_insert(&mut self, inserts: &mut dyn Any, entities: &GenArena<()>);
    /// What it and `inserts` hold before they must grow, for tests.
    #[cfg(test)]
    fn capacities(&self, inserts: Option<&dyn Any>) -> [usize; 2];
}

impl<T: Component> ErasedStorage for Storage<T> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn remove(&mut self, entity: Entity) {
        self.set.get_mut().remove(entity);
    }

    fn apply_insert(&mut self, inserts: &mut dyn Any, entities: &GenArena<()>) {
        let inserts = inserts
            .downcast_mut::<Inserts<T>>()
            .expect("inserts are kept under their own type");
        let Some((entity, value)) = inserts.pop_front() else {
            return;
        };
        if entities.contains(entity.id()) {
            self.set.get_mut().insert(entity, value);
        } else {
            debug!(
                "a `{}` was not added to {entity:?}, which was despawned first",
                type_name::<T>()
            );
        }
    }

    #[cfg(test)]
    fn capacities(&self, inserts: Option<&dyn Any>) -> [usize; 2] {
        [
            self.set.read().expect("not borrowed").capacity(),
            inserts
                .and_then(|inserts| inserts.downcast_ref::<Inserts<T>>())
                .map_or(0, Inserts::capacity),
        ]
    }
}

/// The entities, their components by type, and the resources: the state
/// that systems share.
///
/// Components and resources are borrowed at run time, as with a `RefCell`.
/// Borrowing something that is already borrowed mutably, or borrowing it
/// mutably while it is borrowed, panics with a message that names the type
/// and the running system. So does asking for a component type that is not
/// registered, or a resource there is none of. A system added with an
/// [`Access`](crate::Access) also panics when it borrows a type that its
/// access leaves out.
///
/// Threads can share a world: it is `Send` and `Sync`, and so are its
/// components and resources. A borrow on one thread conflicts with those on
/// the others, and panics rather than wait for them. The parallel schedule
/// ([`Schedule::set_workers`](crate::Schedule::set_workers)) keeps the
/// systems it runs at the same time from conflicting. Threads that share a
/// world without it must spawn and queue commands one at a time: the
/// entities' ids and the commands' order depend on which thread comes first.
/// Two that do so at the same moment panic, but two that miss each other go
/// unnoticed.
///
/// Systems change the world's structure (spawning, despawning, adding and
/// removing components) through [`World::commands`], which the schedule
/// applies after each tick and frame. Setup code and tests can use
/// [`World::spawn`] and [`World::despawn`] directly.
pub struct World {
    /// Waited for, as nothing holds it for longer than one call: a system
    /// may ask who is alive while another spawns.
    entities: Lock<GenArena<()>>,
    /// Whether a command is spawning an entity at this moment.
    spawning: AtomicBool,
    storages: FastHashMap<TypeId, Box<dyn ErasedStorage>>,
    /// Each a `Lock<R>`, `R` the type it is under.
    resources: FastHashMap<TypeId, Box<dyn Any + Send + Sync>>,
    /// The commands not yet made. The first queue is the world's own; each
    /// other is a system's, in the order the parallel schedule runs them.
    queues: Vec<Lock<Queue>>,
    /// How to clear each event type's buffers.
    pub(crate) events: Vec<EventClears>,
    /// Whether a tick has started since the last frame's end.
    pub(crate) ticked: bool,
}

impl World {
    /// An empty world.
    pub fn new() -> Self {
        Self {
            entities: Lock::new(GenArena::new()),
            spawning: AtomicBool::new(false),
            storages: FastHashMap::default(),
            resources: FastHashMap::default(),
            queues: vec![Lock::new(Queue::default())],
            events: Vec::new(),
            ticked: false,
        }
    }

    /// Makes `T` a component type of this world. Registering it again does
    /// nothing.
    pub fn register<T: Component>(&mut self) {
        self.storages.entry(TypeId::of::<T>()).or_insert_with(|| {
            Box::new(Storage::<T> {
                set: Lock::new(SparseSet::new()),
            })
        });
    }

    /// Whether `T` is a registered component type.
    pub fn is_registered<T: Component>(&self) -> bool {
        self.storages.contains_key(&TypeId::of::<T>())
    }

    /// Borrows the components of type `T`, to read them.
    ///
    /// # Panics
    ///
    /// If `T` is not registered, or its components are borrowed mutably.
    pub fn read<T: Component>(&self) -> Read<'_, T> {
        self.check::<T>(Kind::Component, false);
        match self.storage::<T>().set.read() {
            Some(set) => set,
            None => conflict("component", type_name::<T>(), "being changed elsewhere"),
        }
    }

    /// Borrows the components of type `T`, to change them.
    ///
    /// # Panics
    ///
    /// If `T` is not registered, or its components are borrowed.
    pub fn write<T: Component>(&self) -> Write<'_, T> {
        self.check::<T>(Kind::Component, true);
        match self.storage::<T>().set.write() {
            Some(set) => set,
            None => conflict("component", type_name::<T>(), "borrowed elsewhere"),
        }
    }

    /// Adds `resource`, or replaces the one of its type.
    ///
    /// A resource is `Send` and `Sync`, so that threads can share the world.
    /// One that holds an `Rc`, or an OS handle that belongs to one thread,
    /// doesn't compile:
    ///
    /// ```compile_fail,E0277
    /// use std::rc::Rc;
    ///
    /// nadir_ecs::World::new().insert_resource(Rc::new(1));
    /// ```
    ///
    /// Hold an `Arc` instead. A `Mutex` makes a value that is only `Send`
    /// `Sync` too, such as the receiver of a channel. A value that must stay
    /// on its thread can wait in a `thread_local!` of the game's own.
    pub fn insert_resource<R: Send + Sync + 'static>(&mut self, resource: R) {
        self.resources
            .insert(TypeId::of::<R>(), Box::new(Lock::new(resource)));
    }

    /// Whether there is a resource of type `R`.
    pub fn contains_resource<R: 'static>(&self) -> bool {
        self.resources.contains_key(&TypeId::of::<R>())
    }

    /// Borrows the resource of type `R`.
    ///
    /// # Panics
    ///
    /// If there is none, or it is borrowed mutably.
    pub fn resource<R: 'static>(&self) -> Res<'_, R> {
        self.check::<R>(Kind::Resource, false);
        match self.resource_lock::<R>().read() {
            Some(value) => value,
            None => conflict("resource", type_name::<R>(), "being changed elsewhere"),
        }
    }

    /// Borrows the resource of type `R` mutably.
    ///
    /// # Panics
    ///
    /// If there is none, or it is borrowed.
    pub fn resource_mut<R: 'static>(&self) -> ResMut<'_, R> {
        self.check::<R>(Kind::Resource, true);
        match self.resource_lock::<R>().write() {
            Some(value) => value,
            None => conflict("resource", type_name::<R>(), "borrowed elsewhere"),
        }
    }

    /// The commands of a system: structural changes, made when the
    /// schedule applies them, after each tick and after the frame.
    pub fn commands(&self) -> Commands<'_> {
        Commands::new(self)
    }

    /// Whether `entity` is alive: spawned, and not despawned since.
    pub fn is_alive(&self, entity: Entity) -> bool {
        self.entities.wait_to_read().contains(entity.id())
    }

    /// How many entities are alive.
    pub fn entity_count(&self) -> usize {
        self.check_spawning("counted");
        self.entities.wait_to_read().len()
    }

    /// Empties `out`, then puts every entity alive in it, by slot number:
    /// for a tool that lists them, such as the inspector. `out` keeps its
    /// allocation, so a list made each frame allocates nothing once it has
    /// grown; and nothing stays borrowed, so commands may spawn while the
    /// list is walked.
    pub fn entities_into(&self, out: &mut Vec<Entity>) {
        out.clear();
        self.check_spawning("listed");
        let entities = self.entities.wait_to_read();
        out.extend(entities.iter().map(|(id, ())| Entity::new(id)));
    }

    /// Spawns an entity with no components, to add them to.
    pub fn spawn(&mut self) -> EntityMut<'_> {
        let entity = Entity::new(self.entities.get_mut().insert(()));
        EntityMut {
            world: self,
            entity,
        }
    }

    /// Despawns `entity`, with all its components. Returns whether it was
    /// alive; despawning a dead entity does nothing.
    pub fn despawn(&mut self, entity: Entity) -> bool {
        if self.entities.get_mut().remove(entity.id()).is_none() {
            debug!("{entity:?} was despawned already");
            return false;
        }
        for storage in self.storages.values_mut() {
            storage.remove(entity);
        }
        true
    }

    /// Makes every queued command, in the order they were queued. Those of
    /// the systems that the parallel schedule ran are made in the systems'
    /// order, after any queued outside them.
    pub fn apply_commands(&mut self) {
        for at in 0..self.queues.len() {
            // Taken out while its commands are made, and put back, so that it
            // keeps its allocations.
            let mut queue = mem::take(self.queues[at].get_mut());
            self.apply(&mut queue);
            *self.queues[at].get_mut() = queue;
        }
    }

    fn apply(&mut self, queue: &mut Queue) {
        for op in queue.ops.drain(..) {
            match op {
                Op::Insert(type_id) => {
                    if let Some(storage) = self.storages.get_mut(&type_id)
                        && let Some(inserts) = queue.inserts.get_mut(&type_id)
                    {
                        storage.apply_insert(inserts.as_mut(), self.entities.get_mut());
                    }
                }
                Op::Remove(type_id, entity) => {
                    if let Some(storage) = self.storages.get_mut(&type_id) {
                        storage.remove(entity);
                    }
                }
                Op::Despawn(entity) => {
                    self.despawn(entity);
                }
            }
        }
    }

    /// The queue at `place`: the world's own at 0, and then one for each
    /// system that [`World::make_queues`] made room for.
    pub(crate) fn queue(&self, place: usize) -> &Lock<Queue> {
        &self.queues[place]
    }

    /// Makes sure that there is a queue for each of `systems` systems, after
    /// the world's own.
    pub(crate) fn make_queues(&mut self, systems: usize) {
        if self.queues.len() <= systems {
            self.queues.resize_with(systems + 1, Lock::default);
        }
    }

    /// Reserves a new entity, alive at once, for a command.
    pub(crate) fn reserve(&self) -> Entity {
        self.check_spawning("spawned");
        // Relaxed: the flag guards nothing. It only tells a thread that
        // spawns too, a mistake, from one that asks who is alive.
        let mut entities = match self.entities.write() {
            Some(entities) => entities,
            None if self.spawning.load(Ordering::Relaxed) => race("the entities are in use"),
            None => self.entities.wait_to_write(),
        };
        self.spawning.store(true, Ordering::Relaxed);
        let entity = Entity::new(entities.insert(()));
        self.spawning.store(false, Ordering::Relaxed);
        entity
    }

    /// Panics if the running system's access leaves out this borrow.
    fn check<T: 'static>(&self, kind: Kind, writes: bool) {
        if !system::may(self, |access| {
            access.covers(kind, TypeId::of::<T>(), writes)
        }) {
            panic!(
                "the {kind} `{}` is {} outside the system's access (system `{}`): add it \
                 to the `Access` that the system was added with",
                type_name::<T>(),
                if writes { "changed" } else { "read" },
                current_system()
            );
        }
    }

    /// Panics if the running system's access leaves out spawning. `what` is
    /// done to the entities.
    fn check_spawning(&self, what: &str) {
        if !system::may(self, Access::covers_spawning) {
            panic!(
                "entities are {what} outside the system's access (system `{}`): add \
                 `Access::spawns` to the `Access` that the system was added with",
                current_system()
            );
        }
    }

    /// The storage of `T`.
    ///
    /// # Panics
    ///
    /// If `T` is not registered.
    pub(crate) fn storage<T: Component>(&self) -> &Storage<T> {
        let Some(storage) = self.storages.get(&TypeId::of::<T>()) else {
            panic!(
                "the component `{}` is not registered (system `{}`): call \
                 `World::register::<{0}>()` first",
                type_name::<T>(),
                current_system()
            );
        };
        storage
            .as_any()
            .downcast_ref::<Storage<T>>()
            .expect("a storage is kept under its own type")
    }

    /// The resource of type `R`, with nothing else borrowing it.
    pub(crate) fn resource_get_mut<R: 'static>(&mut self) -> Option<&mut R> {
        let lock = self
            .resources
            .get_mut(&TypeId::of::<R>())?
            .downcast_mut::<Lock<R>>()
            .expect("a resource is kept under its own type");
        Some(lock.get_mut())
    }

    fn resource_lock<R: 'static>(&self) -> &Lock<R> {
        let Some(resource) = self.resources.get(&TypeId::of::<R>()) else {
            panic!(
                "there is no resource of type `{}` (system `{}`): insert one with \
                 `World::insert_resource`",
                type_name::<R>(),
                current_system()
            );
        };
        resource
            .downcast_ref::<Lock<R>>()
            .expect("a resource is kept under its own type")
    }

    /// The commands queued and not yet applied, for tests.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        let queues = self.queues.iter();
        queues
            .map(|queue| queue.read().expect("not borrowed").ops.len())
            .sum()
    }

    /// What the world's buffers hold before they must grow, for tests: the
    /// command queue's, each storage's in a fixed order, then each event
    /// type's. (The entity arena reuses freed slots; `nadir-core` tests
    /// that.)
    #[cfg(test)]
    pub(crate) fn capacities(&self) -> Vec<usize> {
        let mut storages: Vec<_> = self.storages.iter().collect();
        storages.sort_by_key(|(type_id, _)| **type_id);
        let mut all = Vec::new();
        // The queues that nothing uses hold nothing.
        for queue in &self.queues {
            let queue = queue.read().expect("not borrowed");
            all.extend(Some(queue.ops.capacity()).filter(|&capacity| capacity > 0));
            for (type_id, storage) in &storages {
                if let Some(inserts) = queue.inserts.get(type_id) {
                    all.extend(storage.capacities(Some(inserts.as_ref())));
                }
            }
        }
        for clears in &self.events {
            all.extend((clears.capacities)(self));
        }
        all
    }
}

/// Panics for two threads that spawn, or queue commands, at the same time.
/// One thread never does: it holds what these need for a moment, inside one
/// call.
pub(crate) fn race(what: &str) -> ! {
    panic!(
        "{what} by another thread (system `{}`): spawn and queue commands from one \
         thread at a time",
        current_system()
    )
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

/// Panics for a borrow that conflicts with another.
fn conflict(kind: &str, name: &str, how: &str) -> ! {
    panic!(
        "the {kind} `{name}` is {how} (system `{}`): end the other borrow first",
        current_system()
    )
}

/// A newly spawned entity, to add components to: [`World::spawn`].
pub struct EntityMut<'w> {
    world: &'w mut World,
    entity: Entity,
}

impl EntityMut<'_> {
    /// Gives the entity the component `value`.
    ///
    /// # Panics
    ///
    /// If `T` is not registered.
    pub fn with<T: Component>(self, value: T) -> Self {
        self.world.write::<T>().insert(self.entity, value);
        self
    }

    /// The entity.
    pub fn id(&self) -> Entity {
        self.entity
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    struct Health;
    impl Component for Health {}

    /// The message of the panic `f` makes on another thread than the test's.
    fn panic_elsewhere(f: impl FnOnce() + Send) -> String {
        std::thread::scope(|scope| {
            let caught = scope.spawn(|| catch_unwind(AssertUnwindSafe(f)));
            let payload = caught
                .join()
                .expect("the panic is caught")
                .expect_err("a panic");
            payload
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default()
        })
    }

    #[test]
    fn threads_can_share_a_world() {
        fn shared<T: Send + Sync>() {}
        shared::<World>();
        let mut world = World::new();
        world.register::<Health>();
        world.insert_resource(3u32);
        let entity = world.spawn().with(Health).id();
        // Readers on two threads at once, while this one reads too.
        let (health, three) = (world.read::<Health>(), world.resource::<u32>());
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    assert!(world.is_alive(entity));
                    assert!(world.read::<Health>().contains(entity));
                    assert_eq!(*world.resource::<u32>(), 3);
                });
            }
        });
        assert!(health.contains(entity) && *three == 3);
    }

    #[test]
    fn inserting_a_resource_replaces_the_one_of_its_type() {
        let mut world = World::new();
        world.insert_resource(3u32);
        world.insert_resource(4u32);
        world.insert_resource(5u64);
        assert_eq!(*world.resource::<u32>(), 4);
        assert_eq!(world.resource_get_mut::<u32>().copied(), Some(4));
    }

    #[test]
    fn a_borrow_that_conflicts_with_another_threads_panics_at_once() {
        let mut world = World::new();
        world.register::<Health>();
        world.insert_resource(3u32);
        let (health, three) = (world.read::<Health>(), world.resource_mut::<u32>());
        let message = panic_elsewhere(|| drop(world.write::<Health>()));
        assert!(
            message.starts_with(
                "the component `nadir_ecs::world::tests::Health` is borrowed elsewhere"
            ),
            "{message}"
        );
        let message = panic_elsewhere(|| drop(world.resource::<u32>()));
        assert!(
            message.starts_with("the resource `u32` is being changed elsewhere"),
            "{message}"
        );
        drop((health, three));
        assert!(world.write::<Health>().is_empty());
    }

    #[test]
    fn a_spawn_and_a_look_at_who_is_alive_wait_for_each_other() {
        use std::sync::mpsc::channel;
        use std::time::Duration;

        let mut world = World::new();
        let entity = world.spawn().id();
        let (tell, told) = channel();
        let (world, tell) = (&world, &tell);
        let soon = Duration::from_millis(50);
        let patience = Duration::from_secs(30);
        std::thread::scope(|scope| {
            let spawning = world.entities.write().expect("free");
            scope.spawn(move || tell.send(world.is_alive(entity)));
            assert!(told.recv_timeout(soon).is_err(), "it did not wait");
            drop(spawning);
            assert_eq!(told.recv_timeout(patience), Ok(true));

            let asking = world.entities.read().expect("free");
            scope.spawn(move || {
                let spawned = world.commands().spawn().id();
                tell.send(world.is_alive(spawned))
            });
            assert!(told.recv_timeout(soon).is_err(), "it did not wait");
            drop(asking);
            assert_eq!(told.recv_timeout(patience), Ok(true));
        });
        assert_eq!(world.entity_count(), 2);
    }

    #[test]
    fn spawning_and_queueing_from_two_threads_at_once_panics() {
        let mut world = World::new();
        world.register::<Health>();
        let entity = world.spawn().id();
        {
            // As another thread's spawn holds them, for a moment.
            let _spawning = world.entities.write().expect("free");
            world.spawning.store(true, Ordering::Relaxed);
            let message = panic_elsewhere(|| {
                world.commands().spawn();
            });
            assert!(
                message.starts_with("the entities are in use by another thread"),
                "{message}"
            );
        }
        world.spawning.store(false, Ordering::Relaxed);
        {
            let _queueing = world.queue(0).write().expect("free");
            let message = panic_elsewhere(|| world.commands().despawn(entity));
            assert!(
                message.starts_with("a command is being queued by another thread"),
                "{message}"
            );
        }
        {
            let _queueing = world.queue(0).write().expect("free");
            let message = panic_elsewhere(|| world.commands().insert(entity, Health));
            assert!(
                message.starts_with("a command is being queued by another thread"),
                "{message}"
            );
        }
        // Nothing of theirs was queued, and the world goes on.
        assert_eq!((world.queued(), world.entity_count()), (0, 1));
        world.commands().insert(entity, Health);
        world.apply_commands();
        assert!(world.read::<Health>().contains(entity));
    }
}
