# nadir-stats

Stats and modifiers for games: a base for each stat of a thing, such as a
ship's speed, and the modifiers that items, skills and auras put on it,
with stacking groups, conditions, caps and expiry, and a list of where
each value comes from.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine
for top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games use it through
[nadir_engine](https://crates.io/crates/nadir_engine), which re-exports it
as `nadir::stats`, and whose component `Stats` keeps an entity's stats,
saves them, and removes the modifiers whose time is up; depend on it
directly to use it on its own. It uses no other crate.

## Status

Version 0.5: the API will change before 1.0.

Built:

- a table of a game's stats, stacking groups and tags by name, which gives
  small ids for code to use, while data and saves use the names;
- flat, percent and multiplying modifiers, applied in one fixed order,
  each with the number of its source;
- stacking groups: only the highest value counts, only the lowest, or each
  by a factor less than the one before;
- conditions: a modifier counts only while the thing has some tags, or
  lacks others;
- a least and a most for each stat, applied last;
- modifiers that expire at a tick of the caller's clock;
- values worked out again only for the stats a change touches, with no
  allocation once a block has grown;
- each value's contributions, in the order they apply, for a tooltip.

Not built: a formula of a stat's own, in place of the one order, and stats
that depend on other stats. The crate has no clock, by design: the caller
says what tick it is.

## Usage

```toml
[dependencies]
nadir-stats = "0.5"
```

A ship gets an engine that adds to its speed, and a boost that counts only
while the ship is boosting:

```rust
use std::sync::Arc;

use nadir_stats::{Caps, Modifier, Op, SourceId, StatBlock, StatDefs};

// Once, as the game starts.
let mut defs = StatDefs::new();
let speed = defs.stat("speed", Caps::between(0.0, 400.0));
let boosting = defs.tag("boosting");
let defs = Arc::new(defs);

// The game's own numbers for its items.
let (engine, booster) = (SourceId(1), SourceId(2));

let mut ship = StatBlock::new(&defs);
ship.set_base(speed, 100.0);
ship.add(Modifier::new(speed, Op::Flat, 20.0, engine));
ship.add(Modifier::new(speed, Op::Percent, 50.0, engine));
ship.add(Modifier::new(speed, Op::Multiply, 2.0, booster).when(boosting));
assert_eq!(ship.value(speed), 180.0); // (100 + 20) × 1.5

ship.insert_tags(boosting);
assert_eq!(ship.value(speed), 360.0); // (100 + 20) × 1.5 × 2

// Without its engine.
ship.remove_source(engine);
assert_eq!(ship.value(speed), 200.0);
```

The same value, as a tooltip lists it, with a slow that expires:

```rust
use std::sync::Arc;

use nadir_stats::{Caps, Modifier, Op, Origin, SourceId, Stacking, StatBlock, StatDefs, Step};

let mut defs = StatDefs::new();
let speed = defs.stat("speed", Caps::at_least(0.0));
// Of several slows, only the worst counts.
let slow = defs.group("slow", Step::Percent, Stacking::Lowest);
let mut ship = StatBlock::new(&Arc::new(defs));
ship.set_base(speed, 100.0);
ship.add_until(Modifier::new(speed, Op::Group(slow), -30.0, SourceId(1)), 60);
ship.add_until(Modifier::new(speed, Op::Group(slow), -50.0, SourceId(2)), 40);

let list = |ship: &StatBlock| -> Vec<(u64, f32)> {
    let parts = ship.contributions(speed);
    parts
        .map(|part| match part.origin {
            Origin::Modifier(applied) => (applied.modifier.source.0, part.amount),
            Origin::Base | Origin::Cap => (0, part.amount),
        })
        .collect()
};
// The weaker slow is listed, and takes nothing.
assert_eq!(list(&ship), [(0, 100.0), (2, -50.0), (1, 0.0)]);
assert_eq!(ship.value(speed), 50.0);

// At tick 40 the worst is over, and the other counts.
ship.remove_expired(40);
assert_eq!(list(&ship), [(0, 100.0), (1, -30.0)]);
assert_eq!(ship.value(speed), 70.0);
```

What to know:

- **The order** is the base plus every flat modifier, plus every percent of
  that, times every multiplier, and then the caps. Percents add up, and
  multipliers compound.
- **One table for a game.** An id, a group or a tag of another `StatDefs`
  panics where the block can tell. So do an empty name, a name used twice
  and a 65th tag, as the game fills its table.
- **Numbers.** A base that is not finite becomes 0, and a modifier's value
  the one that changes nothing, so a stat's value is always finite.
- **Expiry** is the caller's: `add_until` only keeps the tick, and
  `remove_expired` removes what is due. `postpone` puts the expiries off,
  for a thing whose time stands still. In Nadir's engine, the component
  `Stats` and its systems do all three.
- **Saves:** a block is made again from its bases, its tags, its
  `modifiers()` and its `next_id()`, which `restore` takes.

## Documentation

- API reference: https://docs.rs/nadir-stats
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/stats.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
