# Subsystem: `nadir-ecs`

A small, safe, single-threaded entity-component system. It uses sparse-set
storage and has no `unsafe`. See ADR-0006.

## Why ECS, and why this one

- **Why ECS at all.** Rust punishes object graphs: entities holding
  references to each other end up as `Rc<RefCell<…>>` webs with runtime
  borrow panics. An ECS stores components in arrays keyed by entity ID, so
  relationships are IDs rather than references.
- **Why sparse sets rather than archetypes.**
  - Sparse sets make add/remove O(1) and iteration is dense per component.
  - The implementation is far smaller and needs no `unsafe`.
  - Archetypes iterate multi-component queries faster, but at our entity
    counts (≤ 5,000 active) the difference sits well inside budget.
  - Revisit only if a benchmark says so.

## Core types

Built in M4.1 as described here; the notes under each block record where
the code settles what this design left open.

```rust
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct Entity(GenIndex);   // index + NonZeroU32 generation, from nadir_core

pub struct SparseSet<T> {
    sparse: Vec<u32>,          // entity index -> dense slot, or u32::MAX
    dense: Vec<Entity>,        // dense slot -> entity
    data: Vec<T>,              // dense slot -> component (parallel to `dense`)
}

impl<T> SparseSet<T> {
    pub fn insert(&mut self, e: Entity, v: T) -> Option<T>;
    pub fn remove(&mut self, e: Entity) -> Option<T>;   // swap_remove, fixes sparse of moved entity
    pub fn get(&self, e: Entity) -> Option<&T>;          // checks generation via dense[slot] == e
    pub fn get_mut(&mut self, e: Entity) -> Option<&mut T>;
    pub fn iter(&self) -> impl Iterator<Item = (Entity, &T)>;
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Entity, &mut T)>;
    pub fn len(&self) -> usize;
}
```

- `Entity` has `index()` and `generation()`, and no public constructor:
  entities come only from the world. The allocator is `nadir_core`'s
  `GenArena<()>`: freed slots are reused, newest first, and a slot whose
  generation counter is exhausted is retired.
- A set does not know which entities are alive, but generations only grow,
  so `insert` tells an older entity of the same slot from a newer one: an
  older one's leftover is replaced, and when a newer entity has a component
  in that slot, a stale caller's insert is dropped and the newer one keeps
  its own. `get`, `get_mut`, `contains` and `remove` find nothing for a
  stale entity.
- So give `write::<T>().insert` only living entities. An insert for a dead
  entity whose slot holds nothing in that set is kept, and no despawn
  removes it. Commands check that their entity is alive when they apply.

## World

```rust
pub struct World {
    entities: RefCell<GenArena<()>>,                               // free list; commands reserve through &World
    storages: FastHashMap<TypeId, Box<dyn ErasedStorage>>,          // RefCell<SparseSet<T>> + queued inserts inside
    resources: FastHashMap<TypeId, RefCell<Box<dyn Any>>>,
    commands: RefCell<Vec<Op>>,                                    // queued structural changes
    events: Vec<EventClears>,                                      // how to clear each event type
}
// The storage of each type knows its name and how to remove an entity. The
// reflection hooks live in nadir-scene's TypeRegistry (M4.2), not here.

impl World {
    pub fn register<T: Component>(&mut self);
    pub fn read<T: Component>(&self) -> Read<'_, T>;      // Ref<SparseSet<T>>
    pub fn write<T: Component>(&self) -> Write<'_, T>;    // RefMut<SparseSet<T>>
    pub fn resource<R: 'static>(&self) -> Res<'_, R>;
    pub fn resource_mut<R: 'static>(&self) -> ResMut<'_, R>;
    pub fn insert_resource<R: 'static>(&mut self, r: R);
    pub fn commands(&self) -> Commands<'_>;
    pub fn is_alive(&self, e: Entity) -> bool;
    pub fn apply_commands(&mut self);
    // direct structural API for setup code and tests (not inside systems):
    pub fn spawn(&mut self) -> EntityMut<'_>;
    pub fn despawn(&mut self, e: Entity) -> bool;     // whether it was alive
}
```

- **`Component`** is a marker trait (`'static`), implemented explicitly:
  `impl Component for Health {}`. The facade defines the components
  (ADR-0014), so it can implement it for each. Types must be registered
  before use. Reading an unregistered type panics with the type name and a
  hint.
- `Read`, `Write`, `Res` and `ResMut` are type aliases of `Ref<SparseSet<T>>`,
  `RefMut<SparseSet<T>>`, `Ref<R>` and `RefMut<R>`. The facade's `App` holds
  the game's `World` (ADR-0022).
- The world also has `is_registered`, `contains_resource` and
  `entity_count`; `spawn()` returns an `EntityMut` with `with(component)`
  and `id()`. `entities_into(&mut Vec<Entity>)` (M7.4, ADR-0062) empties
  the buffer and puts every entity alive in it, by slot number, keeping its
  allocation and holding no borrow after: the inspector's list.
- **Runtime borrow checking:** storages and resources sit behind `RefCell`.
  A conflicting borrow in the same system panics, and the message includes
  the component type name and the current system name, which the schedule
  sets in a thread-local. Tests run every system at least once, so conflicts
  surface in CI.
  - The name is set by a guard that puts the previous name back when the
    system returns or panics. Outside systems it is `(none)`.

## Iterating several components safely

Always **drive iteration from the storage you mutate.** Look up the others by
entity inside the loop. This is safe, needs no `unsafe` iterator tricks, and
is fast when the driving set is the smaller one.

```rust
fn apply_velocity(world: &World, tick: &Tick) {
    let vel = world.read::<Velocity>();
    let mut pos = world.write::<Transform>();
    for (e, t) in pos.iter_mut() {
        if let Some(v) = vel.get(e) {
            t.position += v.0 * tick.dt;
        }
    }
}
```

Helpers cover the common shapes:

- `join2(&a, &b)`: read-only; iterates the smaller of the two.
- `for_each_mut_with(&mut a, &b, |e, a, b| ...)`: one mutable, one read-only.

If two components must both be mutable, iterate one mutably and call
`get_mut` on the other inside the body; each lives in its own `RefMut`.

## Commands (deferred structural changes)

```rust
let mut cmd = world.commands();
let e = cmd.spawn()
    .with(Transform::at(pos))
    .with(Sprite::new(handle, size))
    .id();                  // Entity is reserved immediately (allocator), components applied later
cmd.despawn(enemy);
cmd.insert(e, Stunned { ticks: 30 });
```

- Commands are applied by `World::apply_commands` after each fixed tick and
  after the frame stages: the schedule's `run_fixed` and `run_frame` call
  it. They are applied in the order they were queued.
- `Commands` has `spawn()`, `entity(e)`, `insert(e, c)`, `remove::<T>(e)` and
  `despawn(e)`. `EntityCommands` has `with(c)`, `without::<T>()` and `id()`.
- Nothing is boxed. The queue holds small ops (insert of type T, remove,
  despawn), and an insert's value waits in its own type's queue beside the
  storage. Both are reused, so a steady stream of commands allocates
  nothing once they have grown.
- An insert whose entity was despawned before it applies is dropped, at
  debug level. A command for an unregistered type panics when it is
  queued.
- Despawning an already-dead entity is a no-op that logs at debug level.

## Events

```rust
pub struct Events<T> { tick: Vec<T>, frame: Vec<T> }
impl<T: Clone> Events<T> {
    pub fn send(&mut self, ev: T);              // pushes to both buffers
    pub fn tick_events(&self) -> &[T];          // fixed-stage readers (same tick, writer ordered before reader)
    pub fn frame_events(&self) -> &[T];         // frame-stage readers (all ticks since last frame)
}
```

- `World::add_event::<T>()` adds `Events<T>` as a resource. Writers and
  readers borrow it like any resource:
  `world.resource_mut::<Events<Hit>>().send(hit)`.
- `tick` is cleared at the start of every fixed tick. `frame` is cleared after
  the frame stages. The schedule's `run_fixed` and `run_frame` do both,
  through clear functions that `add_event` records for each type.
- Writers must be ordered before readers, either by stage or by insertion
  order. Use `Schedule::describe` to check, as the debug console's
  `schedule` command does (M7.5).

## Schedule

```rust
pub struct Schedule {
    fixed: [Vec<Entry<Tick>>; FixedStage::ALL.len()],
    frame: [Vec<Entry<Frame>>; FrameStage::ALL.len()],
}
struct Entry<C> {
    name: &'static str,
    run: fn(&World, &C),
    condition: Option<fn(&World) -> bool>,   // run condition, e.g. "only in GameState::InGame"
}
```

- The schedule's API:
  - `add_fixed(stage, name, system)` and `add_frame(stage, name, system)`,
    with `add_fixed_if` and `add_frame_if` taking a run condition
    `fn(&World) -> bool`, asked right before each run.
  - `run_fixed(&mut World, &Tick)`: clear the tick events, run the fixed
    stages, apply the commands.
  - `run_frame(&mut World, &Frame)`: run the frame stages, apply the
    commands, clear the frame events.
  - `FixedStage` and `FrameStage` have `ALL`, in order.
  - `run_system(&World, name, system, &context)` (M9.1, ADR-0067) runs one
    system outside the stages as the schedule runs its own, named and
    timed, applying no commands: nadir-scene's game states run their enter
    and exit systems through it, between ticks.
- Systems run strictly in stage order, then insertion order. There is no
  automatic dependency inference and no parallelism. Names need not be
  unique; they are labels.
- Each system run is wrapped in `profile_scope!(name)` and sets the "current
  system" thread-local used in borrow-panic messages.
- `Schedule::describe()` returns the ordered list, for the console and tests:
  `SystemInfo { stage, name, conditional }`, which displays as
  `tick  Gameplay: player_move`.

## Supporting patterns

- **Hierarchy (minimal):** a `Parent { entity, offset, rotation }`
  component. The facade's `nadir::parent_offsets`, first in `PostMovement`,
  writes each child's `Transform`, its rotation too ("Rotation", below).
  There is no general transform tree (ADR-0022):
  - A parent may have a parent. A child goes with the first entity up its
    chain that has none, its root, by the offsets and rotations on the
    way, so the result does not depend on storage order. Entities on the
    way need no `Transform`. The chain is limited to 8 steps; a longer one,
    a loop, or a root without a `Transform` (a despawned entity ends the
    chain there) leaves the child where it is.
  - Frames draw a child where its root is drawn, between ticks, by the
    offsets and rotations, from its first frame.
  - A child's solid collider is in its parent's way when the child's layer
    is in the parent's mask: give it another layer, or make it a trigger.
- **Stable IDs for saves:** a `SaveId(u64)` component, assigned from a
  world-level counter. Saves never store raw `Entity` values. Both are
  nadir-scene's since M9.4 (ADR-0068): `SaveId`, which the facade
  re-exports, and `SaveIds`, the counter, a resource of every `App` since
  M9.8, which gives out ids from 1; a level's entities have ids from 2^62
  up, which the cook made of their LDtk instance ids (ADR-0078).
- **Tags:** zero-sized components (`struct Enemy;`) use the normal
  `SparseSet<T>`. `Vec<ZST>` never allocates, so tags cost only the
  sparse/dense arrays.

### Rotation

Built in M14.1 as described here (ADR-0106), from the reasoning in
`docs/space-fleet-games.md`, G1. Entities turn, and their children turn
with them, so a game keeps no heading of its own to copy into sprites and
offsets, and a turning ship is drawn turning smoothly between ticks.

```rust
pub struct Transform { pub position: Vec2, pub rotation: f32 } // radians, clockwise
pub struct Parent {
    pub entity: Entity,
    pub offset: Vec2,  // in the parent's frame: turns with the parent
    pub rotation: f32, // added to the parent's rotation
}
```

- `Transform` holds a `rotation` in radians, clockwise on screen, beside its
  position, and `PrevTransform` keeps the angle too. It has no scale: no
  game the study looked at needs one (the user's choice, 2026-12-11).
  Frames interpolate the angle the short way round, `prev +
  angle_delta(prev, current) * alpha`, so a turn across ±π doesn't spin the
  long way. Any angle works, past ±π too: nothing wraps it.
- `Parent`'s `offset` is in the parent's frame: `nadir::parent_offsets`
  turns it by the parent's rotation along the chain, so a child at offset
  (10, 0) of a parent turned by π/2 sits at (0, 10), as +Y is down. The
  child's rotation is its parent's plus `Parent::rotation`. Walking up from
  the child, each step turns what the child is from the step's entity by
  the step's rotation, then adds the step's offset, and the root's
  `Transform` places the result.
- A sprite is drawn turned by its entity's rotation plus its own
  `Sprite::rotation`, which is an offset from the entity's (the user's
  choice, 2026-12-11): art drawn facing up the screen takes π/2, and a
  sprite that must not turn, such as a shadow, goes on an entity of its
  own.
- A polygon collider turns with its entity, about its center, and so do
  the polygon parts of a `Hull` (M14.4, ADR-0117); a box stays aligned
  with the axes, and a collider's offset is not turned (`collision.md`).
- The turning in the tick uses `Vec2::rotate`, whose sine and cosine are
  nadir-core's own `math::sin_cos`, the same bits on every system, so that a
  replay of turning entities hashes alike everywhere (ADR-0025, ADR-0106).
- `Transform` is saved as `{"position": [x, y], "rotation": r}`, and `Parent`
  as `{"entity": id, "offset": [x, y], "rotation": r}`. A save of version 1,
  written before either had a rotation, loads with every rotation 0, as a
  member left out keeps its default; the save format's version stays 1
  (ADR-0106). The world hash covers the rotation.
- The facade's tests (`glue.rs`, `saves/tests.rs`, `app.rs`) check: an angle
  interpolated across ±π takes the short way, both ways; a child at offset
  (10, 0) of a parent turned by π/2 sits at (0, 10); a chain of three
  parents, in every order they could be stored in; a sprite drawn turned by
  its entity and its own rotation, and a child drawn turned with its parent
  between ticks; the engine's version 1 save fixture,
  `crates/engine/tests/saves/v1.ksav`, loaded with rotation 0, and turned
  entities saved and loaded; and a hitch's frame of ticks of turning
  parents that allocates nothing. The determinism test's walkers spin and
  carry flags that turn with them (`docs/04-quality.md`).

### Saved timers

Not built: M15.1 will build it (ADR-0104), from `docs/space-fleet-games.md`,
G5.

- A `Timers` resource, a binary heap of `(due_tick, sequence, key)` where the
  key is a reflected value of the game's, such as a kind and a `SaveId`, with
  `schedule_in(ticks, key)`, `schedule_every(period, key)` and `cancel(key)`.
- An engine system, first in `Gameplay`, will turn due timers into
  `TimerFired` events, by due tick, then by sequence.
- Timers will run on ticks, so they pause with the game and follow its speed
  (M18.1). A repeating timer is due at its last due tick plus its period, so
  it never drifts. Timers will be saved, naming entities by `SaveId`; a timer
  whose entity is gone is dropped.

### Groups

Not built: M18.4 will build them (ADR-0104), from
`docs/space-fleet-games.md`, G4.

- A `Group(u16)` component, and a `Groups` resource that says, per group,
  whether its entities simulate and whether they're drawn. A stopped group's
  entities will be skipped by the engine's systems (movement, triggers,
  pathfinding, animation, sprite extraction, sound emitters), and its
  colliders will leave the collision world until it wakes, so a battle's
  ships never meet the campaign map's.
- `load_level_into(name, group)` will spawn a level's entities into a group
  without removing the current level, and `unload_group` will remove them.
  M18.4's decision record will settle what tile layers and the collision
  grid do per group, as a world has one of each today.
- Groups will be saved, so a save made in a battle loads into the battle.

## Invariants

- `dense.len() == data.len()`, and `sparse[dense[i].index] == i` for all `i`
  (checked by debug assertions and property tests).
- Iteration order of a storage is fully determined by its insert/remove
  history. This is required for deterministic replays.
- No storage or resource is borrowed across systems. All borrows end when the
  system returns.

## Tests

- Property test: random spawn/insert/remove/despawn sequences against a
  `BTreeMap` reference model.
- Generation safety: a stale `Entity` never reads the new occupant's data.
- Borrow-conflict test: two `write::<T>()` calls in one system panic with a
  message naming the system and the type.
- Event buffers: tick versus frame visibility across multiple ticks per
  frame.
- Benchmark: join over 5k entities with 2 and 3 components; spawn/despawn
  churn (`ecs_join2_5k`, `ecs_join3_5k`, `ecs_spawn_despawn` in
  `nadir-bench`).
- Planted bugs each failed a test in M4.1 (see the roadmap): the
  swap-remove fix-up, a despawn that leaves components, removes applied
  before inserts, and frame events cleared late.
