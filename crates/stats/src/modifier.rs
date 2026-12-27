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

//! What changes a stat: a [`Modifier`], and the same one as a
//! [`StatBlock`](crate::StatBlock) holds it, an [`Applied`].

use crate::defs::{GroupId, StatDefs, StatId, Step, Tags};

/// Where a modifier comes from, as the game numbers it: an item, a skill,
/// an aura. [`StatBlock::remove_source`](crate::StatBlock::remove_source)
/// drops every modifier of one, and a tooltip or a debug window turns it
/// back into a name.
///
/// A save keeps the number as it is, so it must mean the same after a load:
/// an entity's [`SaveId`] does, and its `Entity` does not.
///
/// [`SaveId`]: https://docs.rs/nadir-scene/latest/nadir_scene/struct.SaveId.html
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceId(pub u64);

/// How a modifier's value applies (see [`Step`] for the order).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// The value is added: 20 adds 20.
    Flat,
    /// The value is a percent of the base with its flat modifiers, and is
    /// added: 50 adds half of it.
    Percent,
    /// The value multiplies what came before it: 1.5 makes it half as much
    /// again.
    Multiply,
    /// As the group's step says, with the group's other modifiers of the
    /// same stat counted as its [`Stacking`](crate::Stacking) says.
    Group(GroupId),
}

impl Op {
    /// The step it applies in.
    pub(crate) fn step(self, defs: &StatDefs) -> Step {
        match self {
            Self::Flat => Step::Flat,
            Self::Percent => Step::Percent,
            Self::Multiply => Step::Multiply,
            Self::Group(group) => defs.group_step(group),
        }
    }

    /// Its stacking group, if it has one.
    pub(crate) fn group(self) -> Option<GroupId> {
        match self {
            Self::Group(group) => Some(group),
            Self::Flat | Self::Percent | Self::Multiply => None,
        }
    }
}

/// A change to one stat: what it does to it, where it comes from, and when
/// it counts.
///
/// ```
/// use nadir_stats::{Caps, Modifier, Op, SourceId, StatDefs};
///
/// let mut defs = StatDefs::new();
/// let speed = defs.stat("speed", Caps::NONE);
/// let boosting = defs.tag("boosting");
///
/// /// The number the game gave its afterburner.
/// const AFTERBURNER: SourceId = SourceId(7);
///
/// // 40 percent more speed, only while boosting.
/// let burn = Modifier::new(speed, Op::Percent, 40.0, AFTERBURNER).when(boosting);
/// assert_eq!(burn.needs, boosting);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Modifier {
    /// The stat it changes.
    pub stat: StatId,
    /// How its value applies.
    pub op: Op,
    /// How much. One that is not finite changes nothing: a
    /// [`StatBlock`](crate::StatBlock) keeps it as the value that does not,
    /// 0, or 1 for a multiplier.
    pub value: f32,
    /// Where it comes from.
    pub source: SourceId,
    /// It counts only while the block has all of these tags.
    pub needs: Tags,
    /// It counts only while the block has none of these tags.
    pub unless: Tags,
}

impl Modifier {
    /// A change of `stat` by `value`, which always counts.
    pub const fn new(stat: StatId, op: Op, value: f32, source: SourceId) -> Self {
        Self {
            stat,
            op,
            value,
            source,
            needs: Tags::NONE,
            unless: Tags::NONE,
        }
    }

    /// It, counting only while the block has all of `tags` too.
    #[must_use]
    pub fn when(mut self, tags: Tags) -> Self {
        self.needs |= tags;
        self
    }

    /// It, counting only while the block has none of `tags` either.
    #[must_use]
    pub fn unless(mut self, tags: Tags) -> Self {
        self.unless |= tags;
        self
    }

    /// Whether it counts in a block that has `tags`.
    pub const fn holds(&self, tags: Tags) -> bool {
        tags.contains(self.needs) && !tags.intersects(self.unless)
    }
}

/// A modifier's id in the [`StatBlock`](crate::StatBlock) it was added to,
/// which never gives another modifier the same one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ModifierId(u64);

impl ModifierId {
    /// A block's first.
    pub(crate) const FIRST: Self = Self(0);

    /// The greatest that [`ModifierId::from_number`] reads: as many again
    /// are left for a block to give, which it cannot run out of.
    const LAST_READ: u64 = u64::MAX / 2;

    /// It as a number, for a save.
    pub const fn number(self) -> u64 {
        self.0
    }

    /// The id that [`ModifierId::number`] gave as `number`, or `None` for a
    /// number so great, over 9 × 10¹⁸, that no block gave it.
    pub const fn from_number(number: u64) -> Option<Self> {
        if number <= Self::LAST_READ {
            Some(Self(number))
        } else {
            None
        }
    }

    /// The one after it.
    pub(crate) const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// A modifier in a [`StatBlock`](crate::StatBlock).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Applied {
    /// Its id in the block.
    pub id: ModifierId,
    /// The modifier.
    pub modifier: Modifier,
    /// The tick it expires at, if it does: by the clock of whoever calls
    /// [`StatBlock::remove_expired`](crate::StatBlock::remove_expired).
    pub until: Option<u64>,
}

impl Applied {
    /// `modifier` with the id `id`, until the tick `until` if it is given:
    /// one that a save held, for
    /// [`StatBlock::restore`](crate::StatBlock::restore).
    pub const fn new(id: ModifierId, modifier: Modifier, until: Option<u64>) -> Self {
        Self {
            id,
            modifier,
            until,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Caps, Stacking};

    #[test]
    fn a_modifier_counts_with_all_it_needs_and_none_it_refuses() {
        let mut defs = StatDefs::new();
        let speed = defs.stat("speed", Caps::NONE);
        let (a, b, c) = (defs.tag("a"), defs.tag("b"), defs.tag("c"));
        let always = Modifier::new(speed, Op::Flat, 1.0, SourceId(1));
        for tags in [Tags::NONE, a, a | b | c] {
            assert!(always.holds(tags));
        }
        // Each call adds to what it asked before.
        let picky = always.when(a).when(b).unless(c);
        assert_eq!((picky.needs, picky.unless), (a | b, c));
        assert!(picky.holds(a | b));
        for tags in [Tags::NONE, a, b, a | b | c, c] {
            assert!(!picky.holds(tags), "{tags:?}");
        }
    }

    #[test]
    fn an_op_applies_in_its_step_and_a_group_s_in_the_group_s() {
        let mut defs = StatDefs::new();
        let aura = defs.group("aura", Step::Multiply, Stacking::Highest);
        assert_eq!(Op::Flat.step(&defs), Step::Flat);
        assert_eq!(Op::Percent.step(&defs), Step::Percent);
        assert_eq!(Op::Multiply.step(&defs), Step::Multiply);
        assert_eq!(Op::Group(aura).step(&defs), Step::Multiply);
        assert_eq!(Op::Group(aura).group(), Some(aura));
        assert_eq!(Op::Percent.group(), None);
        assert!(Step::Flat < Step::Percent && Step::Percent < Step::Multiply);
    }

    #[test]
    fn an_id_is_read_back_from_its_number_with_room_for_as_many_more() {
        for number in [0, 1, u64::MAX / 2] {
            let id = ModifierId::from_number(number).expect("a block can give it");
            assert_eq!(id.number(), number);
            assert_eq!(id.next().number(), number + 1);
        }
        assert_eq!(ModifierId::from_number(u64::MAX / 2 + 1), None);
        assert_eq!(ModifierId::from_number(u64::MAX), None);
    }
}
