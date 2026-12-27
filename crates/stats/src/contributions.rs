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

//! Where a stat's value comes from: [`Contributions`], which works the
//! value out a step at a time. The block keeps the last step's total as the
//! stat's value, so what a tooltip lists is how the value was made.

use std::iter::FusedIterator;
use std::slice;

use crate::defs::{Caps, GroupId, StatDefs, Step, Tags};
use crate::modifier::Applied;

/// Something that a stat's value comes from: an item of
/// [`Contributions`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Contribution<'a> {
    /// What it is.
    pub origin: Origin<'a>,
    /// What it added to the value, below 0 if it took from it: 0 for a
    /// modifier whose group counts another in its place.
    pub amount: f32,
    /// What the value came to with it. The last one's is the stat's value.
    pub total: f32,
}

/// What a [`Contribution`] comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Origin<'a> {
    /// The stat's base.
    Base,
    /// A modifier that counts now.
    Modifier(&'a Applied),
    /// The stat's caps, which moved the value to the nearer of the two.
    Cap,
}

/// Where a stat's value comes from, in the order it was worked out: the
/// base, then each modifier that counts now, and last the caps, if they
/// moved it. [`StatBlock::contributions`](crate::StatBlock::contributions)
/// makes it, and it allocates nothing.
///
/// The amounts add up to the value, to within the rounding of `f32`.
///
/// ```
/// use std::sync::Arc;
///
/// use nadir_stats::{Caps, Modifier, Op, Origin, SourceId, StatBlock, StatDefs};
///
/// let mut defs = StatDefs::new();
/// let hull = defs.stat("hull", Caps::at_most(250.0));
/// let mut ship = StatBlock::new(&Arc::new(defs));
/// ship.set_base(hull, 200.0);
/// ship.add(Modifier::new(hull, Op::Percent, 50.0, SourceId(3)));
///
/// // What a tooltip shows.
/// let names = ["", "", "", "Armor plates"];
/// let lines: Vec<String> = ship
///     .contributions(hull)
///     .map(|part| match part.origin {
///         Origin::Base => format!("Base {}", part.amount),
///         Origin::Modifier(applied) => {
///             let name = names[applied.modifier.source.0 as usize];
///             format!("{name} {:+}", part.amount)
///         }
///         Origin::Cap => format!("At most {}", part.total),
///     })
///     .collect();
/// assert_eq!(lines, ["Base 200", "Armor plates +100", "At most 250"]);
/// ```
#[derive(Clone, Debug)]
pub struct Contributions<'a> {
    defs: &'a StatDefs,
    /// The stat's modifiers that are left, in the order they apply.
    applied: slice::Iter<'a, Applied>,
    tags: Tags,
    base: f32,
    caps: Caps,
    part: Part,
    /// What the value came to so far.
    total: f32,
    /// What it came to after the flat step, which the percents are of.
    after_flat: f32,
    /// The group of the last modifier that counted, and how much of its
    /// next one does.
    group: Option<(GroupId, f32)>,
}

/// What a [`Contributions`] gives next.
#[derive(Clone, Copy, Debug)]
enum Part {
    Base,
    Modifiers,
    Done,
}

impl<'a> Contributions<'a> {
    /// The contributions to a stat of `base` and `caps`, whose modifiers
    /// are `applied`, in a block that has `tags`.
    pub(crate) fn new(
        defs: &'a StatDefs,
        applied: &'a [Applied],
        tags: Tags,
        base: f32,
        caps: Caps,
    ) -> Self {
        Self {
            defs,
            applied: applied.iter(),
            tags,
            base,
            caps,
            part: Part::Base,
            total: 0.0,
            after_flat: 0.0,
            group: None,
        }
    }

    /// Moves the total to `total`.
    fn reach(&mut self, origin: Origin<'a>, total: f32) -> Contribution<'a> {
        let before = self.total;
        self.total = finite(total);
        Contribution {
            origin,
            amount: finite(self.total - before),
            total: self.total,
        }
    }

    /// The total with `applied`, which counts now.
    fn with(&mut self, applied: &Applied) -> f32 {
        let (op, value) = (applied.modifier.op, applied.modifier.value);
        // How much of it counts: all, but in a group whose first it is not.
        let share = match op.group() {
            None => 1.0,
            Some(group) => {
                let share = match self.group {
                    Some((last, next)) if last == group => next,
                    _ => 1.0,
                };
                self.group = Some((group, share * self.defs.stacking(group).falloff()));
                share
            }
        };
        match op.step(self.defs) {
            Step::Flat => {
                self.after_flat = finite(self.total + value * share);
                self.after_flat
            }
            Step::Percent => self.total + self.after_flat * (value * share) / 100.0,
            // In full it is the value itself, with none of the rounding of
            // taking 1 from it and adding it back.
            Step::Multiply if share == 1.0 => self.total * value,
            Step::Multiply => self.total * (1.0 + (value - 1.0) * share),
        }
    }
}

/// `sum`, or the greatest or least `f32` where it went past them: a step
/// takes finite numbers, so it gives no NaN.
fn finite(sum: f32) -> f32 {
    sum.clamp(f32::MIN, f32::MAX)
}

impl<'a> Iterator for Contributions<'a> {
    type Item = Contribution<'a>;

    fn next(&mut self) -> Option<Contribution<'a>> {
        match self.part {
            Part::Base => {
                self.part = Part::Modifiers;
                self.after_flat = self.base;
                Some(self.reach(Origin::Base, self.base))
            }
            Part::Modifiers => {
                let tags = self.tags;
                if let Some(applied) = self.applied.find(|applied| applied.modifier.holds(tags)) {
                    let total = self.with(applied);
                    return Some(self.reach(Origin::Modifier(applied), total));
                }
                self.part = Part::Done;
                let held = self.total.clamp(self.caps.min(), self.caps.max());
                (held != self.total).then(|| self.reach(Origin::Cap, held))
            }
            Part::Done => None,
        }
    }
}

impl FusedIterator for Contributions<'_> {}
