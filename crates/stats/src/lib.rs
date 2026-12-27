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

//! Stats and modifiers for games: a base for each stat of a thing, such as
//! a ship's speed, and the modifiers that items, skills and auras put on
//! it, with stacking groups, conditions, caps and expiry, and a list of
//! where each value comes from.
//!
//! It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a plain
//! library that uses no other crate, and knows nothing of entities, clocks
//! or files (ADR-0137). Games reach it through the `nadir_engine` facade, as
//! `nadir::stats`, whose component `Stats` holds a [`StatBlock`] for an
//! entity, saves it, and removes the modifiers that expire. Use this crate
//! directly to keep stats of your own.
//!
//! The design is in
//! [`docs/subsystems/stats.md`](https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/stats.md).
//!
//! # The parts
//!
//! - **What there is:** [`StatDefs`], a table the game fills once: its
//!   stats by name, each with its [`Caps`]; its stacking groups, each
//!   applying in one [`Step`] with a rule, [`Stacking`]; and its [`Tags`].
//!   Code uses the ids it gives, a [`StatId`] and a [`GroupId`], and data
//!   uses the names.
//! - **What changes a stat:** a [`Modifier`], with an [`Op`], a value, the
//!   [`SourceId`] it comes from, and the tags it needs or refuses.
//! - **A thing's stats:** a [`StatBlock`], with the values, each worked out
//!   when what it depends on changes. It gives each modifier a
//!   [`ModifierId`], and holds it as an [`Applied`].
//! - **Where a value comes from:** [`Contributions`], a list of
//!   [`Contribution`]s, each with its [`Origin`].
//!
//! # The order
//!
//! A stat's value is worked out in this order, whatever the order its
//! modifiers were added in:
//!
//! 1. the base, plus every flat modifier;
//! 2. plus every percent, each of what step 1 came to;
//! 3. times every multiplier;
//! 4. held within the stat's caps.
//!
//! So a base of 100 with 20 flat, 50 percent and a multiplier of 2 is
//! (100 + 20) × 1.5 × 2 = 360. A stacking group's modifiers join the step
//! that the group names, after those of no group.
//!
//! # Example
//!
//! A ship with two armor auras, of which the better one counts, and a
//! modifier that expires:
//!
//! ```
//! use std::sync::Arc;
//!
//! use nadir_stats::{Caps, Modifier, Op, SourceId, Stacking, StatBlock, StatDefs, Step};
//!
//! let mut defs = StatDefs::new();
//! let armor = defs.stat("armor", Caps::at_least(0.0));
//! let aura = defs.group("armor aura", Step::Percent, Stacking::Highest);
//! let defs = Arc::new(defs);
//!
//! let mut ship = StatBlock::new(&defs);
//! ship.set_base(armor, 200.0);
//! let (flagship, escort, acid) = (SourceId(1), SourceId(2), SourceId(3));
//! ship.add(Modifier::new(armor, Op::Group(aura), 10.0, escort));
//! ship.add(Modifier::new(armor, Op::Group(aura), 25.0, flagship));
//! assert_eq!(ship.value(armor), 250.0); // 25 percent more, not 35.
//!
//! // Acid takes half of it off, until tick 120.
//! ship.add_until(Modifier::new(armor, Op::Multiply, 0.5, acid), 120);
//! assert_eq!(ship.value(armor), 125.0);
//! assert_eq!(ship.remove_expired(119), 0);
//! assert_eq!(ship.remove_expired(120), 1);
//! assert_eq!(ship.value(armor), 250.0);
//!
//! // The flagship is gone: the escort's aura counts now.
//! ship.remove_source(flagship);
//! assert_eq!(ship.value(armor), 220.0);
//! ```
//!
//! # What to know
//!
//! - An id, a group or a tag of another [`StatDefs`] than the block's
//!   panics where it can be told, so keep one table for a game.
//! - A value that is not finite never gets into a block: a base becomes 0,
//!   and a modifier's value the one that changes nothing. A stat's value
//!   is always finite, and within its caps.
//! - A block is `Send` and `Sync`. Reading it takes `&self`, and nothing is
//!   worked out on a read.

mod block;
mod contributions;
mod defs;
mod modifier;

// The README's examples are compiled as doc tests too.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub use block::{StatBlock, StatError};
pub use contributions::{Contribution, Contributions, Origin};
pub use defs::{Caps, GroupId, Stacking, StatDefs, StatId, Step, Tags};
pub use modifier::{Applied, Modifier, ModifierId, Op, SourceId};
