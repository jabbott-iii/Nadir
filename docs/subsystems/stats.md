# Subsystem: `nadir-stats`

Stats and modifiers: a base for each stat of a thing, such as a ship's
speed, and what items, skills and auras do to it. M17.5 built it as
described here. A value is worked out in one fixed order, only when
something it depends on changes, and a list says where each part of it
comes from. It is the crate `nadir-stats`, at layer 2, whose library uses
no other crate, and the facade re-exports it as `nadir::stats`. The
facade's component `Stats` keeps a block of stats for an entity, saves
it, and removes the modifiers whose time is up (ADR-0137: a crate of its
own, a table of names, and the order flat, percent, multiply).

## Why this design

- **A crate of its own.** The rules are the same whatever holds the
  stats, so the crate knows nothing of entities, clocks or files. It is
  tested alone, and a tool or another engine can use it. The facade adds
  the entity, the clock and the save.
- **Names for data, ids for code.** A game lists its stats once, by name,
  as it starts. Its code then uses small ids, so reading a value is an
  index into a list, while tables, prefabs and saves use the names, which
  mean the same after the list's order changes.
- **One order for every stat.** With modifiers applied in the order they
  came, the same items would give different values, depending on which was
  put on first. A fixed order makes a value depend only on what is there.
- **Work on a change, not on a read.** A ship's stats are read many times
  a tick, by movement, weapons and the AI, and change a few times a
  second. So each change works out the stats it touches, and a read is
  free. The cost is that ten changes to one stat work it out ten times.
- **The list and the value are one computation.** The value of a stat is
  the last total of its list of contributions, so a tooltip cannot say
  something else than the game does.

## The table

```rust
pub struct StatDefs { /* ... */ }           // shared in an Arc
impl StatDefs {
    pub const MAX_TAGS: usize = 64;
    pub fn stat(&mut self, name: &str, caps: Caps) -> StatId;
    pub fn group(&mut self, name: &str, step: Step, stacking: Stacking) -> GroupId;
    pub fn tag(&mut self, name: &str) -> Tags;
    pub fn find_stat(&self, name: &str) -> Option<StatId>; // and find_group, find_tag
}

pub struct Caps { /* NONE, at_least, at_most, between */ }
pub enum Step { Flat, Percent, Multiply }
pub enum Stacking { Highest, Lowest, Diminishing(f32) }
```

A game makes one table, and every block shares it. An empty name, a name
used twice, caps that are not finite or cross, a factor outside 0 to 1,
or a 65th tag is a mistake in the game's code, and panics as the game
starts. `Tags` is a set of up to 64 tags in one `u64`, joined with `|`.

## The order

A stat's value is worked out in four steps:

1. **Flat:** the base, plus every flat modifier.
2. **Percent:** plus every percent, each of what step 1 came to. They add
   up: two of 50 double the value.
3. **Multiply:** times every multiplier. They compound: two of 1.5 make
   it 2.25 times as much.
4. **Caps:** held within the stat's least and most.

A base of 100 with 20 flat, 50 percent and a multiplier of 2 is
(100 + 20) × 1.5 × 2 = 360. Within a step, the modifiers of no group come
first, then each group's, in the order the groups were added to the table.
This order changes only how the result is rounded, but it is fixed, so a
block given the same changes has the same bits on every machine.

A **stacking group** belongs to one step, and says how its modifiers count
together, for each stat apart:

| Rule | What counts | For |
| :- | :- | :- |
| `Highest` | The one of the highest value | Auras, of which the best applies |
| `Lowest` | The one of the lowest value | Slowdowns, whose percents are below 0 |
| `Diminishing(f)` | All: the strongest in full, each one after it `f` times as much as the one before | Many copies of one module |

The strongest is the one furthest from changing nothing: from 0, or from 1
for a multiplier. A multiplier that counts by a share `s` multiplies by
`1 + (value - 1) × s`. Of two alike, the first added comes first.

## A block

```rust
pub struct Modifier {                       // non_exhaustive: made with `new`
    pub stat: StatId,
    pub op: Op,                             // Flat, Percent, Multiply, Group(GroupId)
    pub value: f32,
    pub source: SourceId,                   // the game's own number: an item, a skill
    pub needs: Tags,                        // counts only with all of these: `when`
    pub unless: Tags,                       // and with none of these: `unless`
}

impl StatBlock {
    pub fn new(defs: &Arc<StatDefs>) -> Self;
    pub fn value(&self, stat: StatId) -> f32;
    pub fn set_base(&mut self, stat: StatId, base: f32);
    pub fn insert_tags(&mut self, tags: Tags);   // and remove_tags
    pub fn add(&mut self, modifier: Modifier) -> ModifierId;
    pub fn add_until(&mut self, modifier: Modifier, until: u64) -> ModifierId;
    pub fn remove(&mut self, id: ModifierId) -> Option<Modifier>;
    pub fn remove_source(&mut self, source: SourceId) -> usize;
    pub fn remove_expired(&mut self, now: u64) -> usize;
    pub fn postpone(&mut self, ticks: u64);      // every expiry, for a thing whose time stands still
    pub fn contributions(&self, stat: StatId) -> Contributions<'_>;
    pub fn modifiers(&self) -> &[Applied];       // with next_id and restore, for saves
}
```

- **Storage.** The modifiers are one list, sorted by stat, then by step,
  then by group, then as the group counts them. So a stat's modifiers are
  one run of the list, already in the order they apply, and working the
  value out is one pass over it. Adding or removing one moves those after
  it, which is cheap for the tens of modifiers a thing has.
- **Changes.** Each method marks the stats it changes and works those out
  before it returns. A tag works out only the stats that have a modifier
  which asks about it. Nothing is allocated, unless the block holds more
  modifiers than it ever did.
- **Conditions.** A modifier whose tags do not hold does not count, and in
  a group it does not stand in the way: the next best counts.
- **Numbers.** A value that is not finite never gets in: a base becomes 0,
  and a modifier's value the one that changes nothing. A sum past the
  greatest `f32` stops there, so a stat's value is always finite.
- **An id, a group or a tag of another table** panics where the block can
  tell: when its number is past the end of the block's own.

`contributions` lists the base, each modifier that counts now, and last
the cap, if it moved the value. Each has the `amount` it added and the
`total` it came to. A modifier whose group counts another in its place is
listed with 0, so that a tooltip can show it struck out. The amounts add
up to the value, to within the rounding of `f32`.

A game shows the list in its own screens, and in development builds in a
window of its own, added with `App::add_debug_window`: only the game can
turn a `SourceId` into a name. The engine has no such window.

## In the facade

```rust
pub struct Stats(pub StatBlock);            // a component
impl Stats {
    pub fn new(defs: &Arc<StatDefs>) -> Self;
    pub fn value(&self, stat: StatId) -> f32;
    pub fn add_for(&mut self, ticks: u64, modifier: Modifier, entity: Entity,
                   timers: &mut Timers) -> ModifierId;
}
impl App {
    pub fn add_stats(self, defs: StatDefs) -> Self;
}
```

- **`App::add_stats`** gives the world the table, as the resource
  `Arc<StatDefs>`, and registers `Stats` as a saved component. A game that
  does not call it has no stats, and its saves and world hashes are as
  they were.
- **Expiry** goes through `Timers` (`ecs.md`, "Saved timers"). `add_for`
  sets a timer of the engine's own key type, `StatExpiry`, which names the
  entity. The engine's system `nadir::stat_expiry`, right after
  `nadir::timers` in the tick's `Gameplay` stage, calls `remove_expired`
  on that entity's block when it fires. So a modifier added for `n` ticks
  is gone `n` ticks later, for every system after that one, and its time
  stands still while the game is paused. It stands still too while the
  entity's group is stopped (`ecs.md`, "Groups"): for each tick of that,
  `nadir::timers` puts the timer off by a tick, and the modifier's `until`
  with it (`StatBlock::postpone`), so that a tooltip's time left stays true.
- **A modifier removed early** leaves its timer to fire and change
  nothing, as `Timers::cancel` reads every timer of its type. A despawned
  entity's timers are dropped. A copy of the component on another entity
  has the modifiers but no timers for them, so add those again.

### What a save holds

```jsonc
"Stats": {
  "base": { "speed": 100.0, "hull": 0.0 },
  "tags": ["burning"],
  "modifiers": [
    { "id": 0, "stat": "speed", "op": "Percent", "value": 50.0, "source": 1, "until": 50 },
    { "id": 2, "stat": "speed", "op": { "Group": "aura" }, "value": 10.0, "source": 2,
      "needs": ["burning"], "unless": ["docked"] }
  ],
  "next_id": 4
}
```

- Every base is written, 0 too, so that a save's go over a prefab's whole.
  `needs`, `unless` and `until` are written only where a modifier has
  them. The values are not written: a load works them out.
- A prefab or a level may write `Stats` by hand. Each member may be left
  out. A modifier needs its `stat`, `op` and `value`; its `source` is
  else 0, and its `id` the next. In a prefab that extends another, `base`
  changes the stats it names, and `tags` and `modifiers` replace the
  whole list.
- `until` is a tick of the save's own `Timers`. A modifier given one by
  hand has no timer, so it stays: give it in code, with `add_for`.
- A name the table lacks, a number that is not finite, or an id used twice
  is an error that names its place. So a game that removes a stat cannot
  load a save that has it.
- The save format's version stays 1, as `Stats` is one more component by
  its name.

## Invariants

- A block's values depend only on its table, bases, modifiers and tags,
  not on the order in which modifiers of different values were added.
- A stat's value is finite and within its caps.
- The last contribution's total is the value, bit for bit.
- A block restored from its parts equals the block they came from.
- A change works out the stats it changes, and no other.
- Changing a block that has held as many modifiers before allocates
  nothing.

## Tests

- `crates/stats/src/block/tests.rs`: the order, in all six orders of
  adding, and each operation, to exact values; the three stacking rules in
  each step; conditions; caps, applied last; removal by id, by source and
  by tick; which stats each kind of change works out; numbers that are not
  finite or too great; restoring; and ids of another table. 200 random
  blocks, through 60 changes each, are compared with a second way of
  working the values out, in `f64`, and their amounts are added up.
- `crates/stats/src/defs.rs`, `modifier.rs`: the table's names and
  refusals, sets of tags, and ids read back from numbers.
- `crates/engine/src/entity_stats/tests.rs`: a modifier gone at its tick,
  and what each stage sees; removal before its time; a pause; a despawned
  entity; a save and load halfway, which keep the block and the tick it
  goes at; stats written by hand; each way they can be refused; the
  parallel schedule against the serial one; and, with `dev`, a frame of 15
  ticks of 200 changing blocks that allocates nothing.
