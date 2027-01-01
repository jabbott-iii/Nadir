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

//! An entity's stats: the [`StatBlock`], with its bases, its modifiers and
//! its tags, and the value of each stat, worked out again when one of them
//! changes.

use std::cmp::Ordering;
use std::fmt;
use std::sync::Arc;

use crate::contributions::Contributions;
use crate::defs::{Stacking, StatDefs, StatId, Step, Tags};
use crate::modifier::{Applied, Modifier, ModifierId, Op, SourceId};

/// The stats of one thing, such as a ship: a base for each stat of its
/// [`StatDefs`], the modifiers on them, and the tags that say which
/// modifiers count now.
///
/// - **The value** of a stat is its base, plus its flat modifiers, plus its
///   percents of that, times its multipliers, then held within its caps
///   ([`Step`], ADR-0137). [`StatBlock::contributions`] lists what each
///   added.
/// - **Work is done on a change.** Each method that changes the block works
///   out again the stats it changed, and no other, so
///   [`StatBlock::value`] only reads a number. Changing it allocates
///   nothing, unless it holds more modifiers than it ever did.
/// - **Time** is the caller's: [`StatBlock::add_until`] keeps the tick a
///   modifier expires at, [`StatBlock::remove_expired`] drops those whose
///   tick has come, and [`StatBlock::postpone`] puts them off.
/// - **The same everywhere:** a block given the same changes in the same
///   order has the same values, bit for bit, on every machine.
///
/// ```
/// use std::sync::Arc;
///
/// use nadir_stats::{Caps, Modifier, Op, SourceId, StatBlock, StatDefs};
///
/// let mut defs = StatDefs::new();
/// let speed = defs.stat("speed", Caps::at_most(400.0));
/// let boosting = defs.tag("boosting");
/// let (engine, boost) = (SourceId(1), SourceId(2));
///
/// let mut ship = StatBlock::new(&Arc::new(defs));
/// ship.set_base(speed, 100.0);
/// ship.add(Modifier::new(speed, Op::Flat, 20.0, engine));
/// ship.add(Modifier::new(speed, Op::Percent, 50.0, engine));
/// ship.add(Modifier::new(speed, Op::Multiply, 2.0, boost).when(boosting));
/// assert_eq!(ship.value(speed), 180.0); // (100 + 20) × 1.5
///
/// ship.insert_tags(boosting);
/// assert_eq!(ship.value(speed), 360.0);
///
/// // The engine is taken out, with all it gave.
/// assert_eq!(ship.remove_source(engine), 2);
/// assert_eq!(ship.value(speed), 200.0);
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct StatBlock {
    defs: Arc<StatDefs>,
    /// Each stat's, by [`StatId::index`].
    slots: Vec<Slot>,
    /// The modifiers, in the order of [`order`]: each stat's together, as
    /// they apply.
    applied: Vec<Applied>,
    tags: Tags,
    /// The id the next modifier gets.
    next_id: ModifierId,
}

/// One stat of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slot {
    base: f32,
    value: f32,
    /// Whether `value` is to be worked out again: only while a method
    /// changes the block.
    changed: bool,
}

impl StatBlock {
    /// A block of the stats of `defs`, each with a base of 0, with no
    /// modifiers and no tags.
    pub fn new(defs: &Arc<StatDefs>) -> Self {
        let mut block = Self {
            defs: Arc::clone(defs),
            slots: vec![
                Slot {
                    changed: true,
                    ..Slot::default()
                };
                defs.stats().len()
            ],
            applied: Vec::new(),
            tags: Tags::NONE,
            next_id: ModifierId::FIRST,
        };
        // A cap may hold a stat away from 0.
        block.recalculate();
        block
    }

    /// The table its stats are of.
    pub fn defs(&self) -> &Arc<StatDefs> {
        &self.defs
    }

    /// The value of `stat`, always finite and within its caps.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of the block's [`StatDefs`].
    pub fn value(&self, stat: StatId) -> f32 {
        self.slot(stat).value
    }

    /// The base of `stat`: what its modifiers start from.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of the block's [`StatDefs`].
    pub fn base(&self, stat: StatId) -> f32 {
        self.slot(stat).base
    }

    /// Sets the base of `stat`. One that is not finite counts as 0.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of the block's [`StatDefs`].
    pub fn set_base(&mut self, stat: StatId, base: f32) {
        self.slot(stat);
        let slot = &mut self.slots[stat.index()];
        slot.base = if base.is_finite() { base } else { 0.0 };
        slot.changed = true;
        self.recalculate();
    }

    /// The tags it has.
    pub fn tags(&self) -> Tags {
        self.tags
    }

    /// Gives it `tags`, with those it has: the modifiers that need them may
    /// begin to count, and those that refuse them stop.
    ///
    /// # Panics
    ///
    /// If one of them is not of the block's [`StatDefs`].
    pub fn insert_tags(&mut self, tags: Tags) {
        self.check_tags(tags);
        self.set_tags(self.tags | tags);
    }

    /// Takes `tags` from it.
    pub fn remove_tags(&mut self, tags: Tags) {
        self.set_tags(self.tags.without(tags));
    }

    /// Adds `modifier`, until it is removed, and gives its id in this
    /// block.
    ///
    /// # Panics
    ///
    /// If its stat, its group or one of its tags is not of the block's
    /// [`StatDefs`].
    pub fn add(&mut self, modifier: Modifier) -> ModifierId {
        self.insert(modifier, None)
    }

    /// Adds `modifier` as [`StatBlock::add`] does, until the tick `until`:
    /// the [`StatBlock::remove_expired`] of that tick, or of a later one,
    /// drops it, and nothing else does. In an engine's `App`, use the
    /// `add_for` of the facade's `Stats`, which sees to that call.
    ///
    /// # Panics
    ///
    /// As [`StatBlock::add`].
    pub fn add_until(&mut self, modifier: Modifier, until: u64) -> ModifierId {
        self.insert(modifier, Some(until))
    }

    /// Removes the modifier `id` and gives it back, or `None` if it is gone
    /// already.
    pub fn remove(&mut self, id: ModifierId) -> Option<Modifier> {
        let index = self.applied.iter().position(|applied| applied.id == id)?;
        let removed = self.applied.remove(index).modifier;
        self.slots[removed.stat.index()].changed = true;
        self.recalculate();
        Some(removed)
    }

    /// Removes every modifier from `source`, and says how many there were.
    pub fn remove_source(&mut self, source: SourceId) -> usize {
        self.retain(|applied| applied.modifier.source != source)
    }

    /// Removes every modifier that expires at the tick `now` or before it,
    /// and says how many there were.
    pub fn remove_expired(&mut self, now: u64) -> usize {
        self.retain(|applied| applied.until.is_none_or(|until| until > now))
    }

    /// Puts off each modifier that expires by `ticks`: for a thing whose time
    /// stands still while the caller's clock goes on, so that each has as long
    /// left as before. One that would expire past the last tick, `u64::MAX`,
    /// expires at it. No value changes.
    pub fn postpone(&mut self, ticks: u64) {
        for until in self.applied.iter_mut().filter_map(|it| it.until.as_mut()) {
            *until = until.saturating_add(ticks);
        }
    }

    /// The modifiers, whether they count now or not
    /// ([`Modifier::holds`]): each stat's together, in the order they
    /// apply.
    pub fn modifiers(&self) -> &[Applied] {
        &self.applied
    }

    /// Where the value of `stat` comes from: its base, each modifier that
    /// counts now, in the order they apply, and what a cap took or gave.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of the block's [`StatDefs`].
    pub fn contributions(&self, stat: StatId) -> Contributions<'_> {
        let base = self.slot(stat).base;
        let start = self
            .applied
            .partition_point(|applied| applied.modifier.stat < stat);
        let of_stat =
            self.applied[start..].partition_point(|applied| applied.modifier.stat == stat);
        Contributions::new(
            &self.defs,
            &self.applied[start..start + of_stat],
            self.tags,
            base,
            self.defs.caps(stat),
        )
    }

    /// The id that the next modifier added gets, for a save: see
    /// [`StatBlock::restore`].
    pub fn next_id(&self) -> ModifierId {
        self.next_id
    }

    /// Replaces the modifiers with `modifiers`, in any order, each with the
    /// id it had when it was saved. The next one added gets `next_id`, or
    /// the id after the greatest of theirs, if that is greater.
    ///
    /// # Errors
    ///
    /// [`StatError::DuplicateId`] if two have one id: the block is then
    /// left as it was.
    ///
    /// # Panics
    ///
    /// As [`StatBlock::add`], for each.
    pub fn restore(
        &mut self,
        mut modifiers: Vec<Applied>,
        next_id: ModifierId,
    ) -> Result<(), StatError> {
        for applied in &mut modifiers {
            applied.modifier = self.checked(applied.modifier);
        }
        modifiers.sort_unstable_by_key(|applied| applied.id);
        if let Some(two) = modifiers.windows(2).find(|two| two[0].id == two[1].id) {
            return Err(StatError::DuplicateId(two[0].id));
        }
        let after = modifiers
            .last()
            .map_or(ModifierId::FIRST, |last| last.id.next());
        self.next_id = next_id.max(after);
        modifiers.sort_unstable_by(|a, b| order(&self.defs, a, b));
        self.applied = modifiers;
        for slot in &mut self.slots {
            slot.changed = true;
        }
        self.recalculate();
        Ok(())
    }

    fn slot(&self, stat: StatId) -> &Slot {
        self.slots
            .get(stat.index())
            .unwrap_or_else(|| panic!("{stat:?} is not a stat of this block's `StatDefs`"))
    }

    fn check_tags(&self, tags: Tags) {
        assert!(
            self.defs.all_tags().contains(tags),
            "{tags:?} has a tag that this block's `StatDefs` has not"
        );
    }

    /// `modifier`, of this block's stats, groups and tags, with a value
    /// that is not finite replaced by the one that changes nothing.
    fn checked(&self, mut modifier: Modifier) -> Modifier {
        self.slot(modifier.stat);
        self.check_tags(modifier.needs | modifier.unless);
        let step = modifier.op.step(&self.defs);
        if !modifier.value.is_finite() {
            modifier.value = neutral(step);
        }
        modifier
    }

    fn insert(&mut self, modifier: Modifier, until: Option<u64>) -> ModifierId {
        let id = self.next_id;
        let added = Applied::new(id, self.checked(modifier), until);
        self.next_id = id.next();
        let place = self
            .applied
            .partition_point(|applied| order(&self.defs, applied, &added) == Ordering::Less);
        self.applied.insert(place, added);
        self.slots[modifier.stat.index()].changed = true;
        self.recalculate();
        id
    }

    /// Drops the modifiers that `keep` refuses, and says how many.
    fn retain(&mut self, keep: impl Fn(&Applied) -> bool) -> usize {
        let before = self.applied.len();
        let slots = &mut self.slots;
        self.applied.retain(|applied| {
            let kept = keep(applied);
            slots[applied.modifier.stat.index()].changed |= !kept;
            kept
        });
        self.recalculate();
        before - self.applied.len()
    }

    fn set_tags(&mut self, tags: Tags) {
        let turned = self.tags.difference(tags);
        self.tags = tags;
        for applied in &self.applied {
            let modifier = &applied.modifier;
            if turned.intersects(modifier.needs | modifier.unless) {
                self.slots[modifier.stat.index()].changed = true;
            }
        }
        self.recalculate();
    }

    /// Works out the value of each stat that changed.
    fn recalculate(&mut self) {
        for stat in self.defs.stats() {
            if self.slots[stat.index()].changed {
                let last = self.contributions(stat).last();
                let value = last.expect("the base is always listed").total;
                let slot = &mut self.slots[stat.index()];
                slot.value = value;
                slot.changed = false;
            }
        }
    }
}

/// The value that changes nothing in `step`.
pub(crate) fn neutral(step: Step) -> f32 {
    match step {
        Step::Flat | Step::Percent => 0.0,
        Step::Multiply => 1.0,
    }
}

/// The order that a block keeps its modifiers in, and applies them in: by
/// stat, by step, those of no group before the groups', each group's
/// together, as its stacking counts them, and then as they were added.
fn order(defs: &StatDefs, a: &Applied, b: &Applied) -> Ordering {
    let place = |applied: &Applied| {
        let Modifier { stat, op, .. } = applied.modifier;
        (stat, op.step(defs), op.group())
    };
    let counted = || match a.modifier.op {
        // Of one group, as their places are the same.
        Op::Group(group) => {
            let neutral = neutral(defs.group_step(group));
            let (a, b) = (a.modifier.value, b.modifier.value);
            match defs.stacking(group) {
                Stacking::Highest => b.total_cmp(&a),
                Stacking::Lowest => a.total_cmp(&b),
                Stacking::Diminishing(_) => (b - neutral).abs().total_cmp(&(a - neutral).abs()),
            }
        }
        Op::Flat | Op::Percent | Op::Multiply => Ordering::Equal,
    };
    place(a)
        .cmp(&place(b))
        .then_with(counted)
        .then_with(|| a.id.cmp(&b.id))
}

/// Why a [`StatBlock`] refused what it was given.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatError {
    /// Two modifiers have one id.
    DuplicateId(ModifierId),
}

impl fmt::Display for StatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateId(id) => write!(f, "two modifiers have the id {}", id.number()),
        }
    }
}

impl std::error::Error for StatError {}

#[cfg(test)]
mod tests;
