# Subsystem: `nadir-ecs`

A small, safe entity-component system. It uses sparse-set storage and has no
`unsafe`. Its schedule runs systems one at a time (ADR-0006), or, given worker
threads, runs at the same time those whose data doesn't overlap (ADR-0128).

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
    entities: Lock<GenArena<()>>,                                  // free list; commands reserve through &World
    spawning: AtomicBool,                                          // tells a second spawn at the same moment
    storages: FastHashMap<TypeId, Box<dyn ErasedStorage>>,          // a Lock<SparseSet<T>> each
    resources: FastHashMap<TypeId, Box<dyn Any + Send + Sync>>,     // a Lock<R> each
    queues: Vec<Lock<Queue>>,                                      // queued structural changes: the world's own, then one per parallel system
    events: Vec<EventClears>,                                      // how to clear each event type
}
struct Lock<T>(RwLock<T>);     // std's: "A world threads can share"
// The storage of each type knows its name and how to remove an entity. The
// reflection hooks live in nadir-scene's TypeRegistry (M4.2), not here.

impl World {
    pub fn register<T: Component>(&mut self);
    pub fn read<T: Component>(&self) -> Read<'_, T>;      // Res<SparseSet<T>>
    pub fn write<T: Component>(&self) -> Write<'_, T>;    // ResMut<SparseSet<T>>
    pub fn resource<R: 'static>(&self) -> Res<'_, R>;
    pub fn resource_mut<R: 'static>(&self) -> ResMut<'_, R>;
    pub fn insert_resource<R: Send + Sync + 'static>(&mut self, r: R);
    pub fn commands(&self) -> Commands<'_>;
    pub fn is_alive(&self, e: Entity) -> bool;
    pub fn apply_commands(&mut self);
    // direct structural API for setup code and tests (not inside systems):
    pub fn spawn(&mut self) -> EntityMut<'_>;
    pub fn despawn(&mut self, e: Entity) -> bool;     // whether it was alive
}
```

- **`Component`** is a marker trait (`Send + Sync + 'static`), implemented explicitly:
  `impl Component for Health {}`. The facade defines the components
  (ADR-0014), so it can implement it for each. Types must be registered
  before use. Reading an unregistered type panics with the type name and a
  hint.
- `Res` and `ResMut` are the borrows of a resource, which end when they are
  dropped; `Read` and `Write` are aliases of `Res<SparseSet<T>>` and
  `ResMut<SparseSet<T>>`. The facade's `App` holds the game's `World`
  (ADR-0022).
- The world also has `is_registered`, `contains_resource` and
  `entity_count`; `spawn()` returns an `EntityMut` with `with(component)`
  and `id()`. `entities_into(&mut Vec<Entity>)` (M7.10, ADR-0062) empties
  the buffer and puts every entity alive in it, by slot number, keeping its
  allocation and holding no borrow after: the inspector's list.
- **Runtime borrow checking:** storages and resources sit behind locks that
  are never waited for, which behave as a `RefCell` does.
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
`get_mut` on the other inside the body; each lives in its own `Write`.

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
- No command is boxed. A queue holds small ops (insert of type T, remove,
  despawn), and an insert's value waits beside them, with the queue's other
  inserts of its type. Both are reused, so a steady stream of commands
  allocates nothing once they have grown. The parallel schedule gives each
  system a queue of its own.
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
- So a tick never sees what was sent between two ticks, by a frame system or
  as a state changes. After a frame that had no tick, `run_frame` clears
  `tick` too: a game at a `SimSpeed` of 0 may run such frames for hours, and
  what they send would pile up there (M18.1).
- Writers must be ordered before readers, either by stage or by insertion
  order. Use `Schedule::describe` to check, as the debug console's
  `schedule` command does (M7.11).

## Schedule

```rust
pub struct Schedule {
    fixed: [Vec<Entry<Tick>>; FixedStage::ALL.len()],
    frame: [Vec<Entry<Frame>>; FrameStage::ALL.len()],
    parallel: Option<Parallel>,              // None for the serial schedule (M16.7)
}
struct Entry<C> {
    name: &'static str,
    run: fn(&World, &C),
    condition: Option<fn(&World) -> bool>,   // run condition, e.g. "only in GameState::InGame"
    access: Option<Arc<Access>>,             // what it may borrow; anything, if None (M16.7)
}
```

- The schedule's API:
  - `add_fixed(stage, name, system)` and `add_frame(stage, name, system)`,
    with `add_fixed_if` and `add_frame_if` taking a run condition
    `fn(&World) -> bool`, asked right before each run.
  - `add_fixed_with`, `add_frame_with`, `add_fixed_if_with` and
    `add_frame_if_with` do the same for a system with its `Access`, and
    `set_workers` chooses the parallel schedule (M16.7, "The parallel
    schedule").
  - `run_fixed(&mut World, &Tick)`: clear the tick events, run the fixed
    stages, apply the commands.
  - `run_frame(&mut World, &Frame)`: run the frame stages, apply the
    commands, clear the frame events.
  - `FixedStage` and `FrameStage` have `ALL`, in order.
  - `run_system(&World, name, system, &context)` (M9.1, ADR-0067) runs one
    system outside the stages as the schedule runs its own, named and
    timed, applying no commands: nadir-scene's game states, and a game's own
    modes, run their enter and exit systems through it, between ticks.
- Systems run strictly in stage order, then insertion order, one at a time
  unless `set_workers` chose the parallel schedule. Nothing works out an
  order from what systems use. Names need not be unique; they are labels.
- Each system run is wrapped in `profile_scope!(name)` and sets the "current
  system" thread-local used in borrow-panic messages.
- `Schedule::describe()` returns the ordered list, for the console and tests:
  `SystemInfo { stage, name, conditional, access }`, which displays as
  `tick  Gameplay: player_move`, or with its access as
  `tick  Movement: move [reads Velocity; writes Position]`. The engine's
  systems show theirs since M16.8.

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
  M9.7, which gives out ids from 1; a level's entities have ids from 2^62
  up, which the cook made of their LDtk instance ids (ADR-0078).
- **Tags:** zero-sized components (`struct Enemy;`) use the normal
  `SparseSet<T>`. `Vec<ZST>` never allocates, so tags cost only the
  sparse/dense arrays.

### Rotation

Built in M13.1 as described here (ADR-0106), from the reasoning in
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
  the polygon parts of a `Hull` (M13.4, ADR-0117); a box stays aligned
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

Built in M14.1 as described here (ADR-0121), from the reasoning in
`docs/space-fleet-games.md`, G5, in the facade's `timers` module. Games
schedule work by tick, such as a factory that finishes, a cooldown, a
respawn or an entry that expires, without counting ticks themselves, and
the schedule survives a save.

```rust
pub trait TimerKey: FromValue + Clone + PartialEq + Send + Sync {
    fn entity(&self) -> Option<Entity> { None } // the entity the timer is for
}
pub struct TimerFired<K> { pub key: K, pub tick: u64 } // an event per key type

impl App {
    pub fn add_timers<K: TimerKey>(self) -> Self;
}
impl Timers { // a resource of every App
    pub fn schedule_in<K: TimerKey>(&mut self, ticks: u64, key: K) -> u64; // the due tick
    pub fn schedule_every<K: TimerKey>(&mut self, period: u64, key: K) -> u64;
    pub fn cancel<K: TimerKey>(&mut self, key: &K) -> usize; // how many it dropped
    pub fn tick(&self) -> u64;
    pub fn len(&self) -> usize;
}
```

- **Keys.** A key is a reflected value of the game's, such as a kind of
  timer and the entity it is for (the user's choice, 2026-12-15). It comes
  back in the timer's `TimerFired`, and names the timers `cancel` drops,
  by equality. `App::add_timers::<K>()` adds a key type: a list of its
  timers inside the one `Timers` resource, and the event
  `TimerFired<K>`. A game may add several, and the engine adds its
  own: `App::add_stats` adds the one that expires stats' modifiers (M17.5,
  `stats.md`), and rules (M18.8) will add theirs. Two key types of one
  reflected name panic, as their timers would be one list in a save.
  Scheduling a type the game did not add panics, as a command for an
  unregistered component does.
- **The clock.** `Timers` count ticks of their own: one for each tick that
  runs while the game is not paused, counted as the tick starts, before its
  `Input` stage, so that every system of a tick reads the same. So timers
  pause with the game, and follow its speed (`SimSpeed`, M18.1) as ticks do,
  but not one entity's `TimeScale`. The timer of an entity in a stopped group
  waits while the clock goes on ("Groups", a point below). A load puts the
  clock back where the save had it.
- **Scheduling.** `schedule_in(ticks, key)` is due at the clock plus
  `ticks`; `schedule_every(period, key)` at the clock plus `period`, then
  every `period` after. A wait or period of 0 counts as 1, so the soonest a
  timer fires is the tick after the one that scheduled it, from whichever
  stage, and a repeating timer can never fire forever in one tick. Each
  timer takes the next number of a sequence that all key types share.
- **Firing.** The engine's system `nadir::timers`, first in `Gameplay`
  and not while paused, sends a `TimerFired` for each timer due, by due
  tick, then by sequence, one key type after another, in the order they
  were added. A repeating timer is next due at its due tick plus its
  period, not at the tick it fired in plus its period, so it never drifts;
  one that fired late, which only a save with its timer due before its
  clock can cause, fires once and comes due again on its grid. One whose
  next due tick is past the clock's last, `u64::MAX`, is dropped.
- **Entities.** A timer whose key names an entity (`TimerKey::entity`) that
  is despawned is dropped when it comes due, without firing: an `Entity`
  has a generation, so a newer entity in the same slot is not the timer's.
  Until then `len` counts it.
- **Groups.** A timer whose key names an entity waits while that entity's
  group is stopped (M18.4, the user's choice, ADR-0144; "Groups", the next
  section). In each such tick, `nadir::timers` puts it off by a tick before it
  fires any, so the timer has as long to go once the group runs as it had when
  the group stopped. A timer that names no entity runs on. Putting timers off
  reads every timer of the game in each tick in which some group is stopped.
- **Storage.** Each key type's timers are a binary heap of `(due_tick,
  sequence, key)`, the soonest on top. Scheduling and firing take time
  logarithmic in the type's timers; `cancel` takes time linear in them, as
  it compares every key. Once a heap and its type's event buffers have
  grown to the most they held, nothing allocates, if cloning a key does
  not.
- **Saves.** Once the game adds a key type, `Timers` is a saved resource
  (`docs/subsystems/scene.md`, "Saves"), written as:

  ```jsonc
  {"tick": 41, "next_sequence": 3, "timers": {"ShipTimer": [
    {"due": 60, "sequence": 1, "every": 30, "key": {"wait": "Cooldown", "ship": null}},
    {"due": 100, "sequence": 0, "key": {"wait": "Repaired", "ship": 7}}
  ]}}
  ```

  Timers are written by due tick, then by sequence, and `every` only for a
  repeating one; a key type with none is left out. A key's `Entity` is
  written as its entity's `SaveId`, as every reflected `Entity` is, and a
  timer whose entity has no save id, or is despawned, is left out of the
  save, as the entity is. Reading needs the game's key types, which the
  facade's reflect contexts carry; a key type the game did not add, a timer
  without its `due`, `sequence` or `key`, a period of 0, or an entity the
  save lacks is an error, and the load fails. The sequence read goes past
  every timer read. A load replaces every timer with the save's, those the
  enter systems of the save's level scheduled too, and a save without
  timers, such as one written before the game added a key type, leaves them
  as they are. The save format's version stays 1: `Timers` is one more
  value among a save's resources.
- The facade's tests (`timers/tests.rs`) check: the firing order by due
  tick, then sequence, in the tick and the frame; a wait from each stage of
  a tick, and one from before the first tick, ending in the same tick; a
  cancel of every timer of a key, of a repeating timer as it first fires,
  and of none of another entity's; a repeating timer's due ticks over 10^6
  periods, fired late by up to 6 ticks each time; the end of the clock; a
  despawned entity's timers dropped, and not a newer entity's in its slot;
  the clock and the timers standing still while paused; the timers of a
  stopped group's entities waiting with it, and coming in order among those
  that run on; a save and load in
  the middle of a wait firing at the same ticks, the save's exact value,
  the entity found again, and a timer scheduled since the save dropped; two
  key types saved side by side; two key types of one name, and a type not
  added, refused; a save's timers read back, and each way one can be
  refused; and a frame of 15 ticks of 2,000 timers that allocates nothing.
  `timers_tick_100k` and `timers_cancel_100k` in `nadir-bench` measure a
  tick and a cancel among 100,000 timers.

### Groups

Built in M18.4 (ADR-0144), from `docs/space-fleet-games.md`, G4, in the facade's
`groups` module. A game that leaves its campaign map for a battle must find the
map as it left it, and must not see or meet anything of it meanwhile. So each
entity is in a **group**, and the game stops or hides the groups that the player
has left.

```rust
pub struct Group(pub u16);        // a component; Group::MAIN is 0

impl Groups {                     // a resource of every App
    pub fn stop(&mut self, group: Group);   // and start
    pub fn hide(&mut self, group: Group);   // and show
    pub fn sleep(&mut self, group: Group);  // stop and hide; and wake
    pub fn is_running(&self, group: Group) -> bool;
    pub fn is_shown(&self, group: Group) -> bool;
    pub fn load_level_into(&mut self, name: &str, group: Group); // asks for it
    pub fn unload(&mut self, group: Group);                      // asks for it
}

impl EntityGroups<'_> {           // for a system to ask about its entities
    pub fn new(world: &World) -> EntityGroups<'_>;
    pub fn group(&self, entity: Entity) -> Group;
    pub fn is_running(&self, entity: Entity) -> bool;
    pub fn is_shown(&self, entity: Entity) -> bool;
}
```

- **Which group.** An entity's own `Group` counts first. Without one, it is in
  that of its nearest `Parent` that has one, up to 8 parents away, and else in
  the main group, 0. So a ship's turrets sleep with their ship, and in a game
  that uses no groups everything is in the main one. `Group` is reflected, as
  its number, so a prefab or a level can give it.
- **Stopped and hidden** are apart. A battle can stand still on the screen behind
  a menu, and a galaxy can go on, unseen, while the player walks a station. A
  group that is both is asleep. What `Groups` says holds for the next system
  that runs, and for what joins the group later.
- **The engine's systems**, in the order they run, do this. A dash means that
  the group's entities are treated as ever:

  | System | Of a stopped group | Of a hidden group |
  | :- | :- | :- |
  | `nadir::groups` | its colliders leave the `Collisions` world, and come back as it starts | — |
  | `nadir::trails` | no place is recorded | — |
  | `nadir::timers` | the timers that name its entities, and their stat modifiers that expire, are put off by a tick | — |
  | `nadir::steering` | nothing steers, or counts as a neighbor | — |
  | `nadir::movement` | nothing moves | — |
  | `nadir::parent_offsets` | — (a child is where its parent is) | — |
  | `nadir::triggers` | its pairs wait | — |
  | `nadir::navigation` | its requests wait, and its last paths stay | — |
  | `nadir::animate` | animators stay at their frames | — |
  | `nadir::particles` | particles stand still | — |
  | `nadir::sound` | emitters are silent | emitters are silent, and listeners and music areas don't count |
  | `nadir::extract_*` | — | sprites, particles, trails and tile layers are left out |

- **A game's own systems** meet the entities of every group. One that works on
  some that may be stopped or hidden asks `EntityGroups` of each, or runs only
  in the mode that they belong to (`scene.md`, "Modes"). `EntityGroups` borrows
  the components `Group` and `Parent` and the resource `Groups`, which the
  system's `Access` has to name.
- **What belongs to no entity** belongs to no group, and goes on: a timer whose
  key names no entity, the zones of `Dangers`, a sound that a system plays at a
  place, and a `Particles::burst`. `Particles::burst_in` puts a burst in a group.
- **The collision world** is rebuilt with the groups that run. `nadir::groups`,
  second in `Input`, does it if the game has stopped or started a group since
  the last rebuild, and `nadir::movement` does it each tick, as before.
  `nadir::triggers` does it again if a system stopped or started a group between
  the two. An entity that the game moves to or from a stopped group is out of the
  collision world, or back in it, from the next movement on, and its trigger
  pairs wait for that. The world holds the tile grid of the lowest-numbered
  running group that has one (`collision.md`, "Groups").
- **Levels.** `load_level_into` loads one into a group, beside those of the
  others, and `unload_group` removes a group (`scene.md`, "Levels"). A system
  has no `&mut World`, so it asks `Groups` for either. `States::settle` makes
  what was asked between ticks, before a save or a load, a transition or a change
  of mode (`scene.md`, "Game states").
- **Saves** keep each entity's `Group`, the groups that are stopped or hidden,
  and the level of each (`scene.md`, "Saves").
- **Cost.** `Groups` keeps the groups that don't run, and those that aren't
  drawn, in two sorted lists. While a list is empty, its question is answered
  without a look at the entity. While it isn't, each system looks up the group
  of each entity that it works on, and `nadir::timers` looks through every timer
  that waits. Nothing allocates once the lists have grown.
- **Determinism.** A tick system that stops a group, or asks for a level, does
  so at the same tick in every replay. One that runs in the frames doesn't
  (`world_hash`'s docs list what frames must not do). Which groups are stopped is
  not in the world's hash, as no resource is, so a test compares it beside the
  hash.
- The facade's tests check each row of the table, in `groups/tests.rs` or beside
  the system, and how each thing goes on as its group wakes. They check a child's
  group, through up to 8 parents; the triggers as groups stop by turns, and as an
  entity of a stopped group is despawned or moves to another; the grid in use;
  paths, in ticks and in background jobs; and that a steady frame with a group
  asleep allocates nothing. `level/tests/in_groups.rs` and
  `saves/tests/in_groups.rs` check the levels and the saves. In
  `crates/engine/tests/groups.rs`, two games go the same way under both
  schedules: a campaign whose map sleeps through its battles, at three pacings of
  its frames, and a crowd of three groups that stop by turns.

## Threads (M16)

The job pool is built, in nadir-core (M16.1; `core.md`, "Jobs"), the
facade's heavy loops use it (M16.2, "The pool in the facade" below), and
its workers run background jobs (M16.3, "Background jobs" below); and the
world is one that threads can share (M16.6, "A world threads can share"
below). nadir-ecs has the parallel schedule (M16.7), and a game chooses it
(M16.8, "The parallel schedule" below). ADR-0128 gives the simulation
threads in two forms that a game chooses between: the single-threaded
schedule described above, the default, whose systems may use a job pool and
background jobs; or the parallel schedule, which runs systems at the same time
when their data does not overlap. Both give the same world with any number of
workers. The sandbox and the fleet run under either (M16.9).

### The pool in the facade (M16.2)

Built in M16.2 as described here.

- `Config::threads` sets the workers of the `JobPool` (`core.md`,
  "Jobs"): `Workers::Auto`, one fewer than the cores, or
  `Workers::Count(n)`, where 0 starts no thread. The default is
  `Count(0)`, so a game that asks for no workers runs on one thread, as
  before (ADR-0128). `App::new` puts the pool in the world as a resource,
  which a game's systems may use for their own loops
  (`nadir::jobs::JobPool`).
- A loop is split only if no entity in it reads what another wrote that
  tick, because the result would change otherwise, and only if it is heavy
  enough to be faster split. Waking the workers takes tens of
  microseconds. The times are medians on an i7-11800H with 15 workers
  (December 22, 2026), of each loop alone, in a throwaway program, while
  other programs kept part of the machine busy; `cargo xtask bench facade`
  times whole ticks:

  | Loop | Split | Why |
  | :- | :- | :- |
  | `nadir::steering`: each entity's neighbors and velocity | from 128 entities | Every velocity is chosen before any is written. 5,000 entities in a crowd take 2.0 ms, against 13.3 ms on one thread; 64 take about as long either way |
  | `nadir::triggers`: each trigger's search for what it overlaps | from 1,000 triggers | No search changes the world. 5,000 take 0.12 ms, against 0.66 ms; 500 are faster on one thread |
  | `nadir::movement`: entities that slide along colliders | never | Each sees where the ones before it went |
  | `nadir::movement`: entities that move freely | never | 5,000 take 10 µs on one thread, and 81 µs split. Since M18.1 the system also reads each entity's `TimeScale`, and all of it takes 26 to 45 µs for 5,000 |
  | `nadir::movement`: rebuilding the collision world | never | It fills one table, in the colliders' order |

- The two limits change the time a tick takes, never its result: a loop
  gives the same bits split or not.
- The workers can't borrow the ECS world. `nadir::steering` copies what it
  reads into slices first: each entity's agent, the velocity each
  collider's entity is expected to keep, and the danger zones. The
  `Collisions` resource holds its `CollisionWorld` in an `Arc`, which the
  loop shares and lets go of before it ends, so the next system can change
  the world again.

### Background jobs (M16.3)

Built in M16.3 as described here (ADR-0128, the background jobs' design,
which the user accepted on 2026-12-22).

```rust
impl Jobs { // a resource of every app
    /// Starts `function` on `input`; the result lands `ticks` ticks later.
    pub fn spawn<I, T, F>(&mut self, name: &'static str, input: I, function: F, ticks: u64) -> JobId<T>
    where
        I: Send + 'static,
        T: Send + 'static,
        F: FnOnce(I) -> T + Send + 'static;
    pub fn take<T: Send + 'static>(&mut self, id: JobId<T>) -> Option<T>; // in its landing tick
    pub fn is_pending<T>(&self, id: JobId<T>) -> bool;
    pub fn cancel<T>(&mut self, id: JobId<T>) -> bool;
}
```

- **What for.** Work that takes longer than a tick, such as a long path
  search. The function owns its input, copied out of the world or behind an
  `Arc`, as the ticks go on while it runs.
- **It lands on a fixed tick.** The result comes back at the start of the
  tick `ticks` after the one that started the job (0 counts as 1), never
  sooner and never later. The engine's system `nadir::jobs`, in the tick
  stage `Input`, lands the jobs due, before a game's first system. If no
  worker has finished one, that tick waits for it, so a slow machine gives
  the same world as a fast one, and a replay matches. At a high `SimSpeed`
  (M18.1) the ticks come sooner, so a job has less time before its tick
  waits for it.
- **Who runs it.** The workers of the app's `JobPool`, the ones that share
  the heavy loops, in the order the jobs were started (`core.md`, "Jobs").
  A worker that runs a job takes no part in a loop until it is done. A job
  that no worker has begun by its tick runs on the main thread there, so
  with no workers, the default, each runs whole in the tick it lands on.
- **Taking it.** `take` gives the result in the tick it lands on, once. A
  result left there is dropped as the next tick starts, with a line in the
  log at debug level, so a job whose entity is gone leaves nothing behind.
  Frame systems get no result sooner: no replay could repeat that, and no
  game has asked for it (the user's choice, 2026-12-22).
- **Paused.** A job's ticks are those that run while the game state isn't
  `Paused`, as a timer's are. The workers go on meanwhile.
- **Saves.** A save keeps no job, and a load leaves those under way as
  they are. A game cancels those that the loaded world has no use for, and
  starts again what it needs.
- **Replays** match as long as the function's result depends on its input
  alone: it reads no clock, and nothing that other threads change.
- **Panics and quitting.** A job's panic is raised again in the tick it
  lands on, with its name. Dropping the app waits for the jobs that a
  worker has begun, and drops the rest.
- **Allocations.** A tick that starts no job allocates nothing, even as
  one lands. Starting one allocates 3 times on Linux and Windows, and up to
  5 on macOS, whose standard library allocates a lock and a condition
  variable (`crates/engine/tests/job_allocations.rs`).
- **Paths.** `Navigation::in_background(ticks)`, which a game inserts in
  place of the engine's `Navigation`, searches each request whole in a job
  of its own, in place of its budget of cells a tick (`collision.md`,
  "Pathfinding"). It is off by default (the user's choice, 2026-12-22): with no
  workers a whole search runs in one tick, where a budget spreads it.

### A world threads can share (M16.6)

Built in M16.6 as described here (ADR-0128, the shared world's design,
which the user accepted on 2026-12-22), but for what M16.7 changed, which the
points below say. `World` is `Send + Sync`, with no `unsafe`. The parallel
schedule shares one between threads.

- **Locks that never wait.** Each storage, resource and command queue sits in
  a `Lock`, a `std::sync::RwLock` taken by `try_read` and `try_write`. A
  conflicting borrow panics at once, naming the system and the type, as
  a `RefCell`'s did, whichever thread holds the other. Waiting would hide
  the conflict, or hang the thread when it holds the other borrow itself.
- **One lock that waits: the entity allocator's** (M16.7). A system may ask
  `is_alive` at the moment another spawns, which is no conflict, so the call
  waits for the spawn to end. It can't hang: a call holds this lock only
  until it returns, and runs none of the game's code meanwhile.
- **After a panic.** Std's locks refuse a value whose writer panicked
  ("poisoning"). A `Lock` gives it as the panic left it, as a `RefCell`
  did, so a test that catches a system's panic can still read the world.
- **What fits in a world.** Components, resources, events, timer keys
  (`TimerKey`), player commands (`PlayerCommand`) and the action sets given
  to `App::add_actions` are `Send + Sync`. One that holds an `Rc`, a `Cell`
  or a `RefCell` doesn't compile: it holds an `Arc`, an atomic or a `Mutex`
  instead. A `Mutex` also makes a value that is only `Send` `Sync`, such as
  a channel's receiver.
- **What doesn't.** A value that must stay on one thread, such as some OS
  handles, can't be a resource. The game keeps it in a `thread_local!` of
  its own. The world has no store for such values until a game needs one
  (the user's choice, 2026-12-22; the roadmap's backlog).
- **Commands from two threads.** `World::commands` works through `&World`,
  so two threads of a program's own could queue at once. Their order, and the
  ids of what they spawn, would depend on which came first, so a push or a
  spawn that meets another thread's panics. The check is no guarantee: two
  that miss each other by a moment both succeed. Under the parallel schedule
  no two meet: each system has a queue of its own, and two that spawn never
  run at the same time.
- **The cost.** One world serves both schedules, so the serial one takes a
  lock where it counted a `RefCell` borrow. A borrow is taken once for a
  whole loop, so loops and ticks cost about the same as before. Each command
  takes one lock, and spawning and despawning through commands takes about
  1.8 times as long as it did with `RefCell` (M16.6's notes in the roadmap
  have the numbers, which M16.7 left as they were).

### The parallel schedule (M16.7, M16.8)

Built in nadir-ecs in M16.7 (ADR-0128, whose design the user accepted on
2026-12-22), and in the facade, the profiler and the engine's own systems in
M16.8, as described here.

```rust
let access = Access::new().reads::<Velocity>().writes::<Position>();
schedule.add_fixed_with(FixedStage::Movement, "move", move_system, access);
schedule.set_workers(Some(pool.background()));   // None: the serial schedule
```

- **Declared access.** A system's `Access` lists the types it uses:
  `reads` and `writes` for components, `reads_resource` and
  `writes_resource`, `reads_events` and `sends_events`, and `spawns` for a
  system that spawns entities, counts them or lists them. Two accesses
  conflict when one writes a type the other reads or writes, or when both
  spawn. A run condition belongs to its system: the access lists what it
  reads too.
- **What runs together.** Stages stay in order, and each ends before the
  next begins. A stage's systems run in waves, one after the other. A system
  goes in the first wave after those of every earlier system it conflicts
  with, so two that conflict keep the order they were added in. The systems
  of a wave run at the same time.
- **A system with no access runs alone,** on the thread that runs the
  schedule. That is where a system belongs that must stay on the main thread,
  or that uses a `thread_local!` of the game's: one with an access may run on
  any thread. A system alone in its wave also runs on that thread, so a loop
  it splits with the `JobPool` gets all the free workers.
- **Checked under both schedules.** A borrow that a system's access leaves
  out panics, naming the system and the type, so a mistake shows before a
  game turns threads on. `run_system` inside a system stays within that
  system's access. A `World` that a system makes for itself isn't checked.
- **Not checked:** a change made through a shared borrow, as by a `Mutex` or
  an atomic in a resource. Its system must declare that it writes the
  resource. Work outside the world, such as logging, may come in another
  order.
- **Commands.** Each system queues its commands apart, and `apply_commands`
  makes them in the order of the systems, after any queued outside them, when
  the tick or the frame ends. `despawn`, `insert` and `remove` need no access
  for that reason. Two systems that spawn never run together, so entities get
  the ids the serial schedule gives them.
- **The same world.** So, if each access names all that its system uses, the
  parallel schedule leaves the world as the serial one does, down to the order
  inside each sparse set, with any number of workers.
- **How the world reaches the workers.** No thread that outlives a call can
  borrow the caller's `&mut World`, and `std::thread::scope` starts threads,
  and allocates, on every call. So a run moves the world into an `Arc` it
  keeps, and each thread clones that `Arc` for as long as it runs a system.
  When every clone is gone the run moves the world back, also when a system
  panics. None of this needs `unsafe`, or allocates once warm.
- **Who runs what.** The threads take the systems of a wave from a list
  behind a lock. The thread that runs the schedule asks workers to help
  (`Background::invite`, `core.md`, "Background jobs"), and takes systems
  too. It never waits for a worker that hasn't woken, or that is busy with a
  background job: it waits only for systems that others have begun.
- **Panics.** No system of a wave begins after one has panicked. Those begun
  end first. Then the panic goes on in the caller, the first by order if
  there are several, so it is the same whatever the threads did. Systems that
  the serial schedule would not have reached may have run.
- **When it pays.** Waking a worker takes tens of microseconds. Medians of
  a tick on an i7-11800H with 7 workers (December 22, 2026), with ticks 8 ms
  apart, in a throwaway program, while other programs kept part of the
  machine busy:

  | A tick | Serial | Parallel |
  | :- | :- | :- |
  | 12 waves of 4 systems of about 3 µs | 0.16 ms | 0.14 ms |
  | 5 waves of 4 systems of about 45 µs | 0.87 ms | 0.35 ms |
  | 2 waves of 8 systems of about 0.5 ms | 8.5 ms | 1.3 ms |
  | 3 waves of a 5 ms system beside 5 of about 3 µs | 15.1 ms | 14.8 ms |

  A wave takes as long as its longest system, so one heavy system is better
  added with no access and split with the pool.
- **Choosing it (M16.8).** `Config::schedule` is `ScheduleMode::Serial`, the
  default, or `ScheduleMode::Parallel`, and `Config::threads` says how many
  workers there are. The parallel schedule with no workers logs a warning, and
  the systems run one at a time.

  ```rust
  let app = App::new(Config {
      threads: Workers::Auto,
      schedule: ScheduleMode::Parallel,
      ..Config::default()
  })
  .add_fixed_system_with(FixedStage::Gameplay, "aim", aim, access);
  ```

- **A game's systems.** `App::add_fixed_system_with` and
  `App::add_frame_system_with` add a system with its access, and
  `add_fixed_system_in_with` and `add_frame_system_in_with` one that runs only
  in a state of the game. Those two add the `StateMachine`, which the condition
  reads, to the access. `add_fixed_system_in_mode_with` and
  `add_frame_system_in_mode_with` add one that runs only in a mode of the
  game's own, and the `Modes` that its condition reads, the first with the
  `StateMachine` too (M18.3). A system added without an access runs alone. The
  engine's `Audio` changes through a shared borrow, so a system that plays a
  sound declares that it writes it.
- **The engine's systems** each declare their access
  (`crates/engine/src/schedule.rs`), but for `nadir::timers`. That one sends
  events of key types that only the game knows, and runs alone, first in its
  stage. The heavy ones use one another's types: `nadir::movement` reads the
  velocities that `nadir::steering` writes, and `nadir::triggers` reads the
  positions that `nadir::parent_offsets` writes. So they run one after another
  under both schedules, and `nadir::steering` and `nadir::triggers` share
  their loops with the pool under both. What the parallel schedule speeds up
  is a game's own systems. `facade_tick_5k`, which has one light system of a
  game's, takes 2.6 ms at best under the serial schedule, and 2.7 ms under the
  parallel one with 15 workers. Its medians ran from 2.6 to 3.3 ms and from
  2.7 to 3.6 ms, in three runs of each on a machine that other programs also
  used (i7-11800H, December 24, 2026).
- **The sandbox and the fleet (M16.9)** take `--schedule serial|parallel`:
  serial by default, and parallel with a worker for each core but one. Their
  systems declare their access, but for these, which run alone:
  - the sandbox's `report`, which counts the main thread's allocations under
    `dev`;
  - in both games, the systems that hash the world for a recording or a
    replay, which read every type;
  - the sandbox's `debug_panic` and `debug_crash`, which go down on the
    thread that runs the app.
- **A light tick is slower under the parallel schedule.** A tick of the
  fleet's battle, of four ships, takes 43 to 73 µs under the serial schedule,
  and 82 to 274 µs under the parallel one with 3 or 15 workers. These are the
  medians of runs of 1,800 ticks taken in turns, six of each, on an i7-11800H
  that other programs kept busy (December 24, 2026). The game's systems take 0.2 to 6 µs each,
  less than waking a worker does, and a wave waits for a worker that the OS
  stops in the middle of a system. So both games keep the serial schedule by
  default.
- **What the tools show.** The profiler has a node, and its trace a track, for
  each worker (`debug-tools.md`, "As built (M16.8)"). The log at the start and
  the console's `schedule` list each system's access.
- **A system's panic on a worker** goes on in the thread that runs the app,
  where the panic hook does not run again. `App::run` finds the report that the
  hook wrote on the worker by the panic's message, so the notice to the player
  still names it. A report of the app's own thread with that message comes
  first. If two systems panic at once with the same words, the notice may name
  either's.

## Invariants

- `dense.len() == data.len()`, and `sparse[dense[i].index] == i` for all `i`
  (checked by debug assertions and property tests).
- Iteration order of a storage is fully determined by its insert/remove
  history. This is required for deterministic replays.
- No storage or resource is borrowed across systems. All borrows end when the
  system returns.
- With every access complete, the parallel schedule leaves the world the
  serial one leaves, with any number of workers.

## Tests

- Property test: random spawn/insert/remove/despawn sequences against a
  `BTreeMap` reference model.
- Generation safety: a stale `Entity` never reads the new occupant's data.
- Borrow-conflict test: two `write::<T>()` calls in one system panic with a
  message naming the system and the type, and a conflict with another
  thread's borrow panics too, without waiting.
- Sharing: `World` is `Send + Sync`, checked when the tests compile, and a
  resource that holds an `Rc` doesn't compile (a doc test of
  `World::insert_resource`). Two threads read one world at once; a spawn or
  a command that meets another thread's panics; `is_alive` and a spawn wait
  for each other; and a value whose writer panicked can still be borrowed.
- The parallel schedule (`parallel/tests.rs`): 200 random schedules of 12
  systems, each on a world run for 6 ticks and 3 frames, whose components,
  resources, events, entities and all that each system saw match the serial
  schedule's after every run, with 0, 1, 2 and 4 workers; systems that wait
  for each other, so they must run at the same time; the waves of small
  schedules; each kind of borrow outside an access, under both schedules;
  panics, and the schedule and the world used after them; and a steady run
  whose buffers don't grow.
- Choosing the schedule (M16.8), in the facade: two systems that wait for
  each other run at the same time, however they are added; the determinism
  test's replay reaches the stored hashes under the parallel schedule with 1
  and 4 workers, and a crowd of 5,000 the serial schedule's; and a warm tick
  in which every thread runs a system allocates nothing on any thread.
- Both schedules in the games (M16.9), the parallel one with 4 workers: a
  fight and a refit of the fleet's, and a walk of the sandbox's, replay to
  the recording's world hashes; a recording made under either
  schedule is the same file, and plays to its end under the other; the fight
  and a second of each of the sandbox's scenes draw the same frames; and
  only the systems named above declare no access.
- Event buffers: tick versus frame visibility across multiple ticks per
  frame.
- Benchmark: join over 5k entities with 2 and 3 components; spawn/despawn
  churn (`ecs_join2_5k`, `ecs_join3_5k`, `ecs_spawn_despawn` in
  `nadir-bench`).
- Planted bugs each failed a test in M4.1 (see the roadmap): the
  swap-remove fix-up, a despawn that leaves components, removes applied
  before inserts, and frame events cleared late.
