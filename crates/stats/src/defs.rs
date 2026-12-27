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

//! What a game's stats are: [`StatDefs`], the table of their names and
//! [`Caps`], of the stacking groups and of the tags, and the small ids that
//! code uses in place of the names.

use std::ops::{BitOr, BitOrAssign};

/// A stat of a [`StatDefs`], such as `speed`: [`StatDefs::stat`] makes it.
/// It means nothing to another `StatDefs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StatId(u16);

impl StatId {
    /// Its place among the stats of its [`StatDefs`], in the order they
    /// were added: the first is 0.
    pub const fn index(self) -> usize {
        self.0 as usize
    }
}

/// A stacking group of a [`StatDefs`]: [`StatDefs::group`] makes it. It
/// means nothing to another `StatDefs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupId(u16);

/// A set of a [`StatDefs`]' tags: what holds for a block now, such as
/// `shields_up`, or what a modifier's condition asks. [`StatDefs::tag`]
/// makes the set of one tag, and `|` joins two sets. It means nothing to
/// another `StatDefs`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Tags(u64);

impl Tags {
    /// No tags.
    pub const NONE: Self = Self(0);

    /// Whether it has no tag.
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// Whether it has every tag of `other`. Every set contains
    /// [`Tags::NONE`].
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether it has any tag of `other`.
    pub const fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// It without the tags of `other`.
    pub(crate) const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The tags that only one of the two has.
    pub(crate) const fn difference(self, other: Self) -> Self {
        Self(self.0 ^ other.0)
    }
}

impl BitOr for Tags {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

impl BitOrAssign for Tags {
    fn bitor_assign(&mut self, other: Self) {
        self.0 |= other.0;
    }
}

/// The least and the most a stat's value can be. They apply last, after
/// every modifier.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Caps {
    min: f32,
    max: f32,
}

impl Caps {
    /// No caps: any finite value.
    pub const NONE: Self = Self {
        min: f32::MIN,
        max: f32::MAX,
    };

    /// `min` or more.
    ///
    /// # Panics
    ///
    /// If `min` is not finite.
    pub const fn at_least(min: f32) -> Self {
        Self::between(min, f32::MAX)
    }

    /// `max` or less.
    ///
    /// # Panics
    ///
    /// If `max` is not finite.
    pub const fn at_most(max: f32) -> Self {
        Self::between(f32::MIN, max)
    }

    /// From `min` to `max`, both included.
    ///
    /// # Panics
    ///
    /// If one is not finite, or `min` is more than `max`.
    pub const fn between(min: f32, max: f32) -> Self {
        assert!(min.is_finite() && max.is_finite(), "a cap must be finite");
        assert!(min <= max, "a stat's least value is more than its most");
        Self { min, max }
    }

    /// The least the value can be.
    pub const fn min(self) -> f32 {
        self.min
    }

    /// The most the value can be.
    pub const fn max(self) -> f32 {
        self.max
    }
}

/// The steps in which modifiers apply to a stat's base, in order
/// (ADR-0137).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// First, the flat modifiers add their values: 20 adds 20.
    Flat,
    /// Then the percents, each of what the flat step came to, are added
    /// together: 50 adds half of it, and two of 50 double it.
    Percent,
    /// Last, each multiplier multiplies what came before it: 1.5 makes it
    /// half as much again, and two of 1.5 make it 2.25 times as much.
    Multiply,
}

/// How the modifiers of one group count together, for each stat and block.
/// Only those whose conditions hold take part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stacking {
    /// Only the one of the highest value counts, as for auras of which the
    /// best one applies. Of two alike, the first added.
    Highest,
    /// Only the one of the lowest value counts, as for slowdowns, whose
    /// percents are below 0. Of two alike, the first added.
    Lowest,
    /// The strongest counts in full, and each one after it this many times
    /// as much as the one before: with 0.5, in full, by a half, by a
    /// quarter, and so on. The strongest is the one furthest from changing
    /// nothing: from 0, or from 1 for a multiplier.
    Diminishing(f32),
}

impl Stacking {
    /// How much of the next modifier of the group counts, for each part of
    /// the one before it that does.
    pub(crate) fn falloff(self) -> f32 {
        match self {
            Self::Highest | Self::Lowest => 0.0,
            Self::Diminishing(factor) => factor,
        }
    }
}

/// A stat, as its table holds it.
#[derive(Clone, Debug, PartialEq)]
struct Stat {
    name: String,
    caps: Caps,
}

/// A stacking group, as its table holds it.
#[derive(Clone, Debug, PartialEq)]
struct Group {
    name: String,
    step: Step,
    stacking: Stacking,
}

/// A game's stats, their caps, its stacking groups and its tags, by name.
///
/// A game fills one as it starts, keeps the ids it gets back for its code,
/// and shares it, in an [`Arc`](std::sync::Arc), between the
/// [`StatBlock`](crate::StatBlock)s of its entities. Data, such as a table
/// of hulls or a save, uses the names, which [`StatDefs::find_stat`] and
/// the like look up.
///
/// ```
/// use nadir_stats::{Caps, Stacking, StatDefs, Step};
///
/// let mut defs = StatDefs::new();
/// let speed = defs.stat("speed", Caps::between(0.0, 400.0));
/// let aura = defs.group("aura", Step::Percent, Stacking::Highest);
/// let boosting = defs.tag("boosting");
///
/// assert_eq!(defs.find_stat("speed"), Some(speed));
/// assert_eq!(defs.stat_name(speed), "speed");
/// assert_eq!(defs.find_group("aura"), Some(aura));
/// assert_eq!(defs.find_tag("boosting"), Some(boosting));
/// assert_eq!(defs.find_stat("spede"), None);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatDefs {
    stats: Vec<Stat>,
    groups: Vec<Group>,
    tags: Vec<String>,
}

impl StatDefs {
    /// The most tags a game can have.
    pub const MAX_TAGS: usize = 64;

    /// No stats, groups or tags.
    pub const fn new() -> Self {
        Self {
            stats: Vec::new(),
            groups: Vec::new(),
            tags: Vec::new(),
        }
    }

    /// Adds the stat `name`, whose value stays within `caps`.
    ///
    /// # Panics
    ///
    /// If `name` is empty or another stat's, or there are 65,536 already.
    pub fn stat(&mut self, name: &str, caps: Caps) -> StatId {
        check_name("stats", name, self.stats.iter().map(|stat| &stat.name));
        let id = StatId(next_id("stats", self.stats.len()));
        self.stats.push(Stat {
            name: name.to_string(),
            caps,
        });
        id
    }

    /// Adds the stacking group `name`. Its modifiers apply in `step`, and
    /// count together as `stacking` says.
    ///
    /// # Panics
    ///
    /// If `name` is empty or another group's, the factor of a
    /// [`Stacking::Diminishing`] is not from 0 to 1, or there are 65,536
    /// already.
    pub fn group(&mut self, name: &str, step: Step, stacking: Stacking) -> GroupId {
        check_name("groups", name, self.groups.iter().map(|group| &group.name));
        if let Stacking::Diminishing(factor) = stacking {
            assert!(
                (0.0..=1.0).contains(&factor),
                "the factor of the stacking group `{name}` must be from 0 to 1, not {factor}"
            );
        }
        let id = GroupId(next_id("groups", self.groups.len()));
        self.groups.push(Group {
            name: name.to_string(),
            step,
            stacking,
        });
        id
    }

    /// Adds the tag `name`, and gives the set of it alone.
    ///
    /// # Panics
    ///
    /// If `name` is empty or another tag's, or there are
    /// [`StatDefs::MAX_TAGS`] already.
    pub fn tag(&mut self, name: &str) -> Tags {
        check_name("tags", name, self.tags.iter());
        assert!(
            self.tags.len() < Self::MAX_TAGS,
            "there are at most {} stat tags",
            Self::MAX_TAGS
        );
        let tag = Tags(1 << self.tags.len());
        self.tags.push(name.to_string());
        tag
    }

    /// The stat named `name`, if there is one.
    pub fn find_stat(&self, name: &str) -> Option<StatId> {
        let index = self.stats.iter().position(|stat| stat.name == name)?;
        u16::try_from(index).ok().map(StatId)
    }

    /// The stacking group named `name`, if there is one.
    pub fn find_group(&self, name: &str) -> Option<GroupId> {
        let index = self.groups.iter().position(|group| group.name == name)?;
        u16::try_from(index).ok().map(GroupId)
    }

    /// The set of the tag named `name` alone, if there is one.
    pub fn find_tag(&self, name: &str) -> Option<Tags> {
        let bit = self.tags.iter().position(|tag| tag == name)?;
        Some(Tags(1 << bit))
    }

    /// The stats, in the order they were added.
    pub fn stats(&self) -> impl ExactSizeIterator<Item = StatId> + use<> {
        // There are at most 65,536, as `StatDefs::stat` checks.
        (0..self.stats.len()).map(|index| StatId(index as u16))
    }

    /// A stat's name.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of these stats.
    pub fn stat_name(&self, stat: StatId) -> &str {
        &self.known_stat(stat).name
    }

    /// A stat's caps.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of these stats.
    pub fn caps(&self, stat: StatId) -> Caps {
        self.known_stat(stat).caps
    }

    /// A stacking group's name.
    ///
    /// # Panics
    ///
    /// If `group` is not one of these groups.
    pub fn group_name(&self, group: GroupId) -> &str {
        &self.known_group(group).name
    }

    /// The names of the tags in `tags`, in the order they were added.
    pub fn tag_names(&self, tags: Tags) -> impl Iterator<Item = &str> {
        let named = self.tags.iter().enumerate();
        named
            .filter(move |(bit, _)| tags.intersects(Tags(1 << bit)))
            .map(|(_, name)| name.as_str())
    }

    /// The step in which a group's modifiers apply.
    pub(crate) fn group_step(&self, group: GroupId) -> Step {
        self.known_group(group).step
    }

    /// How a group's modifiers count together.
    pub(crate) fn stacking(&self, group: GroupId) -> Stacking {
        self.known_group(group).stacking
    }

    /// Every tag there is.
    pub(crate) fn all_tags(&self) -> Tags {
        self.tags
            .iter()
            .enumerate()
            .fold(Tags::NONE, |tags, (bit, _)| tags | Tags(1 << bit))
    }

    fn known_stat(&self, stat: StatId) -> &Stat {
        self.stats
            .get(stat.index())
            .unwrap_or_else(|| panic!("{stat:?} is not a stat of this `StatDefs`"))
    }

    fn known_group(&self, group: GroupId) -> &Group {
        self.groups
            .get(usize::from(group.0))
            .unwrap_or_else(|| panic!("{group:?} is not a stacking group of this `StatDefs`"))
    }
}

/// Checks that `name` is not empty, nor one of `known`: data could not tell
/// the two apart.
///
/// # Panics
///
/// If it is, naming `kind`, what the names are of.
fn check_name<'a>(kind: &str, name: &str, mut known: impl Iterator<Item = &'a String>) {
    assert!(!name.is_empty(), "one of the {kind} has an empty name");
    assert!(
        known.all(|known| known != name),
        "two of the {kind} are named `{name}`"
    );
}

/// The number of the next of `count` things.
///
/// # Panics
///
/// If a `u16` cannot hold it, naming `kind`, what they are.
fn next_id(kind: &str, count: usize) -> u16 {
    u16::try_from(count).unwrap_or_else(|_| panic!("there are at most 65,536 {kind}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_finds_the_id_it_was_added_with() {
        let mut defs = StatDefs::new();
        let speed = defs.stat("speed", Caps::NONE);
        let hull = defs.stat("hull", Caps::between(1.0, 900.0));
        let aura = defs.group("aura", Step::Percent, Stacking::Highest);
        let plating = defs.group("plating", Step::Multiply, Stacking::Diminishing(0.5));
        let boosting = defs.tag("boosting");
        let shields_up = defs.tag("shields_up");

        assert_eq!((speed.index(), hull.index()), (0, 1));
        assert_eq!(defs.stats().collect::<Vec<_>>(), [speed, hull]);
        assert_eq!(defs.find_stat("speed"), Some(speed));
        assert_eq!(defs.find_stat("hull"), Some(hull));
        assert_eq!(defs.stat_name(hull), "hull");
        assert_eq!(defs.caps(speed), Caps::NONE);
        assert_eq!((defs.caps(hull).min(), defs.caps(hull).max()), (1.0, 900.0));

        assert_eq!(defs.find_group("aura"), Some(aura));
        assert_eq!(defs.find_group("plating"), Some(plating));
        assert_eq!(defs.group_name(plating), "plating");
        assert_eq!(defs.group_step(aura), Step::Percent);
        assert_eq!(defs.stacking(plating), Stacking::Diminishing(0.5));

        assert_eq!(defs.find_tag("boosting"), Some(boosting));
        assert_eq!(defs.find_tag("shields_up"), Some(shields_up));
        let both: Vec<&str> = defs.tag_names(shields_up | boosting).collect();
        assert_eq!(both, ["boosting", "shields_up"]);
        assert_eq!(
            defs.tag_names(shields_up).collect::<Vec<_>>(),
            ["shields_up"]
        );
        assert_eq!(defs.all_tags(), boosting | shields_up);

        // A stat, a group and a tag may share a name, but each kind has
        // names of its own.
        assert_eq!(defs.find_stat("aura"), None);
        assert_eq!(defs.find_group("boosting"), None);
        assert_eq!(defs.find_tag("speed"), None);
        defs.tag("speed");
    }

    #[test]
    fn a_set_of_tags_contains_and_meets_others() {
        let mut defs = StatDefs::new();
        let (a, b, c) = (defs.tag("a"), defs.tag("b"), defs.tag("c"));
        let mut both = a;
        both |= b;
        assert_eq!(both, a | b);
        assert!(both.contains(a) && both.contains(b) && both.contains(a | b));
        assert!(!both.contains(c) && !both.contains(b | c));
        assert!(both.intersects(b | c) && !both.intersects(c));
        assert!(both.contains(Tags::NONE) && !both.intersects(Tags::NONE));
        assert!(Tags::NONE.is_empty() && !a.is_empty());
        assert_eq!(Tags::default(), Tags::NONE);
        assert_eq!(both.without(b | c), a);
        assert_eq!(both.difference(b | c), a | c);
    }

    #[test]
    fn there_are_64_tags_at_most() {
        let mut defs = StatDefs::new();
        for index in 0..StatDefs::MAX_TAGS {
            defs.tag(&format!("tag {index}"));
        }
        assert_eq!(defs.all_tags(), Tags(u64::MAX));
        assert_eq!(defs.find_tag("tag 63"), Some(Tags(1 << 63)));
        let refused = std::panic::catch_unwind(move || defs.tag("one more"));
        assert_eq!(message(refused), "there are at most 64 stat tags");
    }

    #[test]
    fn there_are_65_536_stats_at_most() {
        assert_eq!(next_id("stats", 65_535), u16::MAX);
        let refused = std::panic::catch_unwind(|| next_id("stats", 65_536));
        assert_eq!(message(refused), "there are at most 65,536 stats");
    }

    /// The message of the panic that `result` caught.
    fn message<T>(result: std::thread::Result<T>) -> String {
        match result {
            Ok(_) => panic!("it did not panic"),
            Err(payload) => match payload.downcast::<String>() {
                Ok(text) => *text,
                Err(payload) => payload
                    .downcast::<&str>()
                    .map(|text| text.to_string())
                    .expect("a panic's message is text"),
            },
        }
    }

    /// Something that a table refuses to add, with its message.
    type Refused = (fn(&mut StatDefs), &'static str);

    #[test]
    fn names_that_data_could_not_tell_apart_are_refused() {
        let refusal = |add: fn(&mut StatDefs)| {
            message(std::panic::catch_unwind(|| {
                let mut defs = StatDefs::new();
                defs.stat("speed", Caps::NONE);
                defs.group("aura", Step::Flat, Stacking::Lowest);
                defs.tag("boosting");
                add(&mut defs);
            }))
        };
        let cases: [Refused; 6] = [
            (
                |defs| _ = defs.stat("speed", Caps::NONE),
                "two of the stats are named `speed`",
            ),
            (
                |defs| _ = defs.stat("", Caps::NONE),
                "one of the stats has an empty name",
            ),
            (
                |defs| _ = defs.group("aura", Step::Flat, Stacking::Highest),
                "two of the groups are named `aura`",
            ),
            (
                |defs| _ = defs.group("", Step::Flat, Stacking::Highest),
                "one of the groups has an empty name",
            ),
            (
                |defs| _ = defs.tag("boosting"),
                "two of the tags are named `boosting`",
            ),
            (|defs| _ = defs.tag(""), "one of the tags has an empty name"),
        ];
        for (add, expected) in cases {
            assert_eq!(refusal(add), expected);
        }
    }

    /// Caps that cannot be, with the message that says why.
    type BadCaps = (fn() -> Caps, &'static str);

    #[test]
    fn caps_and_factors_that_make_no_sense_are_refused() {
        let finite = "a cap must be finite";
        let bad: [BadCaps; 5] = [
            (|| Caps::at_least(f32::NAN), finite),
            (|| Caps::at_least(f32::NEG_INFINITY), finite),
            (|| Caps::at_most(f32::INFINITY), finite),
            (|| Caps::between(0.0, f32::NAN), finite),
            (
                || Caps::between(2.0, 1.0),
                "a stat's least value is more than its most",
            ),
        ];
        for (make, expected) in bad {
            assert_eq!(message(std::panic::catch_unwind(make)), expected);
        }
        assert_eq!(Caps::between(1.0, 1.0).min(), 1.0);
        assert_eq!(Caps::at_most(3.0).min(), f32::MIN);
        assert_eq!(Caps::at_least(3.0).max(), f32::MAX);

        for factor in [-0.1, 1.1, f32::NAN] {
            let refused = std::panic::catch_unwind(|| {
                StatDefs::new().group("aura", Step::Flat, Stacking::Diminishing(factor))
            });
            assert_eq!(
                message(refused),
                format!(
                    "the factor of the stacking group `aura` must be from 0 to 1, not {factor}"
                )
            );
        }
        for factor in [0.0, 1.0] {
            StatDefs::new().group("aura", Step::Flat, Stacking::Diminishing(factor));
        }
    }

    #[test]
    fn an_id_of_another_table_is_refused() {
        let mut other = StatDefs::new();
        let stat = other.stat("speed", Caps::NONE);
        let group = other.group("aura", Step::Flat, Stacking::Highest);
        let refused = std::panic::catch_unwind(|| StatDefs::new().caps(stat));
        assert_eq!(
            message(refused),
            "StatId(0) is not a stat of this `StatDefs`"
        );
        let refused = std::panic::catch_unwind(|| StatDefs::new().group_name(group).len());
        assert_eq!(
            message(refused),
            "GroupId(0) is not a stacking group of this `StatDefs`"
        );
    }
}
