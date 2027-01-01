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

//! Stats in the facade (roadmap M17.5, ADR-0137): the component [`Stats`],
//! an entity's [`StatBlock`]; how saves, prefabs and levels write it; and
//! the engine's system `nadir::stat_expiry`, which removes the modifiers
//! whose time is up, through the game's [`Timers`].

use std::sync::Arc;

use nadir_core::time::Tick;
use nadir_ecs::{Component, Entity, Events, World};
use nadir_scene::{
    FieldInfo, FromValue, Reflect, ReflectContext, ReflectError, ReflectErrorKind, ReflectKind,
    Value,
};
use nadir_stats::{
    Applied, Modifier, ModifierId, Op, SourceId, StatBlock, StatDefs, StatError, StatId, Tags,
};

use crate::reflected::{object, opaque, pair};
use crate::{EntityGroups, TimerFired, TimerKey, Timers};

/// An entity's stats: a [`StatBlock`] of the table the game gave
/// [`App::add_stats`](crate::App::add_stats).
///
/// - **Changing it** is the block's own work, on the field:
///   `stats.0.set_base(speed, 120.0)`, `stats.0.add(modifier)`. The values
///   are always up to date.
/// - **A modifier for a time** is added with [`Stats::add_for`], which sets
///   a timer in the game's [`Timers`]. The engine's system
///   `nadir::stat_expiry`, second in the tick's `Gameplay` stage, after
///   `nadir::timers`, removes it at its tick. While the game is paused, or
///   its entity's group is stopped ([`Groups`](crate::Groups)), its time
///   stands still. The timer names the entity, so a copy of these
///   stats on another entity keeps the modifier, but has no timer for it.
/// - **Saved** with its entity, and its modifiers' timers with it, so a
///   load goes on with the time each had left. A prefab or a level can give
///   it too, and the inspector (F2, in development builds) shows it.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::prelude::*;
/// use nadir::stats::{Caps, Modifier, Op, SourceId, StatDefs};
///
/// let mut defs = StatDefs::new();
/// let speed = defs.stat("speed", Caps::at_least(0.0));
/// let mut app = App::new(Config::default()).add_stats(defs);
///
/// let mut stats = Stats::new(&app.world().resource());
/// stats.0.set_base(speed, 100.0);
/// let ship = app.world_mut().spawn().with(stats).id();
/// {
///     // Half as fast again, for 30 ticks: half a second.
///     let boost = Modifier::new(speed, Op::Percent, 50.0, SourceId(1));
///     let mut timers = app.world().resource_mut::<Timers>();
///     let mut stats = app.world().write::<Stats>();
///     let stats = stats.get_mut(ship).expect("the ship has stats");
///     stats.add_for(30, boost, ship, &mut timers);
///     assert_eq!(stats.value(speed), 150.0);
/// }
/// let tick = Duration::from_nanos(16_666_667);
/// for _ in 0..30 {
///     app.update(tick, &[]);
/// }
/// let stats = app.world().read::<Stats>();
/// assert_eq!(stats.get(ship).map(|stats| stats.value(speed)), Some(100.0));
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct Stats(pub StatBlock);

impl Component for Stats {}

impl Stats {
    /// The stats of `defs`, each with a base of 0, with no modifiers and no
    /// tags. An app's world has the table given to
    /// [`App::add_stats`](crate::App::add_stats) as the resource
    /// `Arc<StatDefs>`.
    pub fn new(defs: &Arc<StatDefs>) -> Self {
        Self(StatBlock::new(defs))
    }

    /// The value of `stat`, as [`StatBlock::value`] gives it.
    ///
    /// # Panics
    ///
    /// If `stat` is not one of the block's [`StatDefs`].
    pub fn value(&self, stat: StatId) -> f32 {
        self.0.value(stat)
    }

    /// Adds `modifier` for `ticks` ticks after this one, and gives its id in
    /// the block. `entity` is the one these stats are of.
    ///
    /// It is gone from the `Gameplay` stage of the tick when
    /// [`Timers::tick`] is this tick's plus `ticks`, but for the systems of
    /// that tick's `Input` stage, which run before it goes. A wait of 0
    /// counts as 1. Removed sooner, it leaves its timer to fire and change
    /// nothing.
    ///
    /// # Panics
    ///
    /// As [`StatBlock::add`], or if the game did not call
    /// [`App::add_stats`](crate::App::add_stats).
    pub fn add_for(
        &mut self,
        ticks: u64,
        modifier: Modifier,
        entity: Entity,
        timers: &mut Timers,
    ) -> ModifierId {
        let key = StatExpiry {
            entity: Some(entity),
        };
        let until = timers.schedule_in(ticks, key);
        self.0.add_until(modifier, until)
    }
}

nadir_scene::reflect_struct! {
    /// The timer of a modifier that expires: the entity whose [`Stats`] have
    /// one due.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct StatExpiry {
        pub(crate) entity: Option<Entity>,
    }
}

impl TimerKey for StatExpiry {
    fn entity(&self) -> Option<Entity> {
        self.entity
    }
}

/// Whether the game has stats: whether it called
/// [`App::add_stats`](crate::App::add_stats).
fn in_use(world: &World) -> bool {
    world.contains_resource::<Events<TimerFired<StatExpiry>>>()
}

/// Puts off by a tick the end of each modifier of the entities of stopped
/// groups, as `nadir::timers` puts off the timers that end them. It does
/// nothing in an app without stats.
pub(crate) fn postpone(world: &World, groups: &EntityGroups<'_>) {
    if !in_use(world) {
        return;
    }
    for (entity, stats) in world.write::<Stats>().iter_mut() {
        if !groups.is_running(entity) {
            stats.0.postpone(1);
        }
    }
}

/// The engine's system `nadir::stat_expiry`, after `nadir::timers` in each
/// tick's `Gameplay` stage while the game is not paused: removes the
/// modifiers whose timers fired. It does nothing in an app without stats.
pub(crate) fn expire(world: &World, _tick: &Tick) {
    if !in_use(world) {
        return;
    }
    let fired = world.resource::<Events<TimerFired<StatExpiry>>>();
    if fired.tick_events().is_empty() {
        return;
    }
    let mut stats = world.write::<Stats>();
    for fired in fired.tick_events() {
        if let Some(stats) = fired.key.entity.and_then(|entity| stats.get_mut(entity)) {
            stats.0.remove_expired(fired.tick);
        }
    }
}

/// [`Stats`] are written as `{"base": {"<stat>": b, ...}, "tags": ["<tag>",
/// ...], "modifiers": [<modifier>, ...], "next_id": n}`, with the base of
/// every stat, so that a save's go over a prefab's whole. A modifier is
/// `{"id": i, "stat": "<stat>", "op": "Flat", "value": v, "source": s,
/// "needs": ["<tag>", ...], "unless": ["<tag>", ...], "until": t}`, its `op`
/// `"Flat"`, `"Percent"`, `"Multiply"` or `{"Group": "<group>"}`, and
/// `needs`, `unless` and `until` only where it has them.
///
/// Reading them needs the game's stats in the context, which the engine's
/// contexts give once the game calls
/// [`App::add_stats`](crate::App::add_stats). A member left out keeps what
/// it was, as for a struct, and so does a stat that `base` leaves out;
/// `tags` and `modifiers` replace the whole list. A modifier needs its
/// `stat`, `op` and `value`: its `source` is else 0, and its `id` the next
/// that the block gives. A name that is no stat's, group's or tag's, a
/// number that is not finite, or an id that two modifiers have is an error.
///
/// `until` is a tick of the save's timers, which come with it. Nothing
/// expires a modifier that a prefab or a level gives one, so give it in
/// code, with [`Stats::add_for`].
impl Reflect for Stats {
    opaque!(Self::TYPE_NAME);

    fn to_value(&self, cx: &mut ReflectContext<'_>) -> Value {
        let block = &self.0;
        let defs = block.defs();
        let bases = defs.stats().map(|stat| {
            let base = block.base(stat).to_value(cx);
            pair(defs.stat_name(stat), base)
        });
        let base = Value::Object(bases.collect());
        let modifiers = block.modifiers().iter();
        let modifiers = modifiers.map(|applied| modifier_value(defs, applied, cx));
        let modifiers = Value::Array(modifiers.collect());
        Value::Object(vec![
            pair("base", base),
            pair("tags", tags_value(defs, block.tags())),
            pair("modifiers", modifiers),
            pair("next_id", block.next_id().number().to_value(cx)),
        ])
    }

    fn apply_value(
        &mut self,
        value: &Value,
        cx: &mut ReflectContext<'_>,
    ) -> Result<(), ReflectError> {
        let block = &mut self.0;
        let defs = Arc::clone(block.defs());
        let (mut modifiers, mut next_id) = (None, None);
        for (name, member) in object(value, cx, "an entity's stats, an object")? {
            match name.as_str() {
                "base" => cx.field("base", |cx| apply_bases(block, member, cx))?,
                "tags" => {
                    let tags = cx.field("tags", |cx| read_tags(&defs, member, cx))?;
                    block.remove_tags(block.tags());
                    block.insert_tags(tags);
                }
                "modifiers" => modifiers = Some(member),
                "next_id" => next_id = Some(cx.field("next_id", |cx| read_id(member, cx))?),
                _ => cx.unknown_field(Self::TYPE_NAME, name),
            }
        }
        // Last, as the ids given to the modifiers without one come after
        // `next_id`, wherever it is written.
        let next_id = next_id.unwrap_or_else(|| block.next_id());
        match modifiers {
            Some(modifiers) => cx.field("modifiers", |cx| {
                restore_modifiers(block, modifiers, next_id, cx)
            }),
            None => {
                let same = block.modifiers().to_vec();
                block
                    .restore(same, next_id)
                    .expect("a block's modifiers have ids of their own");
                Ok(())
            }
        }
    }
}

impl FromValue for Stats {
    const TYPE_NAME: &'static str = "Stats";

    fn from_value(value: &Value, cx: &mut ReflectContext<'_>) -> Result<Self, ReflectError> {
        let Some(defs) = cx.resource::<Arc<StatDefs>>() else {
            return Err(cx.error(ReflectErrorKind::NoContext {
                needs: "the game's stats, which `App::add_stats` gives",
            }));
        };
        let mut stats = Self::new(defs);
        stats.apply_value(value, cx)?;
        Ok(stats)
    }
}

/// The names of `tags`.
fn tags_value(defs: &StatDefs, tags: Tags) -> Value {
    let names = defs.tag_names(tags);
    Value::Array(names.map(|name| Value::String(name.to_string())).collect())
}

/// A modifier as [`Stats`] write it.
fn modifier_value(defs: &StatDefs, applied: &Applied, cx: &mut ReflectContext<'_>) -> Value {
    let modifier = &applied.modifier;
    let named = |name: &str| Value::String(name.to_string());
    let op = match modifier.op {
        Op::Flat => named("Flat"),
        Op::Percent => named("Percent"),
        Op::Multiply => named("Multiply"),
        Op::Group(group) => Value::Object(vec![pair("Group", named(defs.group_name(group)))]),
    };
    let mut members = vec![
        pair("id", applied.id.number().to_value(cx)),
        pair("stat", named(defs.stat_name(modifier.stat))),
        pair("op", op),
        pair("value", modifier.value.to_value(cx)),
        pair("source", modifier.source.0.to_value(cx)),
    ];
    for (name, tags) in [("needs", modifier.needs), ("unless", modifier.unless)] {
        if !tags.is_empty() {
            members.push(pair(name, tags_value(defs, tags)));
        }
    }
    if let Some(until) = applied.until {
        members.push(pair("until", until.to_value(cx)));
    }
    Value::Object(members)
}

/// Sets each base that `value`, an object by the stats' names, gives.
fn apply_bases(
    block: &mut StatBlock,
    value: &Value,
    cx: &mut ReflectContext<'_>,
) -> Result<(), ReflectError> {
    for (name, base) in object(value, cx, "an object of the stats' bases")? {
        let stat = find("stat", name, block.defs().find_stat(name), cx)?;
        block.set_base(stat, cx.key(name, |cx| finite(base, cx))?);
    }
    Ok(())
}

/// Puts the modifiers of `value`, an array, in place of the block's. Those
/// with no id get the next ones, from `next_id` or after the greatest
/// given.
fn restore_modifiers(
    block: &mut StatBlock,
    value: &Value,
    next_id: ModifierId,
    cx: &mut ReflectContext<'_>,
) -> Result<(), ReflectError> {
    let Value::Array(list) = value else {
        return Err(cx.expected("an array of modifiers", value));
    };
    let mut read = Vec::with_capacity(list.len());
    let mut next = next_id.number();
    for (index, member) in list.iter().enumerate() {
        let one = cx.index(index, |cx| read_modifier(block.defs(), member, cx))?;
        if let Some(id) = one.id {
            next = next.max(id.number() + 1);
        }
        read.push(one);
    }
    let mut modifiers = Vec::with_capacity(read.len());
    for one in read {
        let id = match one.id {
            Some(id) => id,
            None => {
                let id = id_of(next, cx)?;
                next += 1;
                id
            }
        };
        modifiers.push(Applied::new(id, one.modifier, one.until));
    }
    let ids: Vec<ModifierId> = modifiers.iter().map(|applied| applied.id).collect();
    let next = id_of(next, cx)?;
    block.restore(modifiers, next).map_err(|error| match error {
        StatError::DuplicateId(id) => {
            let second = ids.iter().rposition(|&other| other == id).unwrap_or(0);
            let id = Value::Int(i64::try_from(id.number()).unwrap_or(i64::MAX));
            cx.index(second, |cx| {
                cx.field("id", |cx| {
                    cx.expected("an id that no other modifier has", &id)
                })
            })
        }
        _ => cx.expected("modifiers that a block takes", value),
    })
}

/// A modifier as data gives it.
struct ReadModifier {
    id: Option<ModifierId>,
    modifier: Modifier,
    until: Option<u64>,
}

/// The modifier `value`, an object.
fn read_modifier(
    defs: &StatDefs,
    value: &Value,
    cx: &mut ReflectContext<'_>,
) -> Result<ReadModifier, ReflectError> {
    let (mut id, mut stat, mut op, mut amount, mut until) = (None, None, None, None, None);
    let (mut source, mut needs, mut unless) = (SourceId::default(), Tags::NONE, Tags::NONE);
    for (name, member) in object(value, cx, "a modifier, an object")? {
        match name.as_str() {
            "id" => id = Some(cx.field("id", |cx| read_id(member, cx))?),
            "stat" => {
                stat = Some(cx.field("stat", |cx| {
                    let name = text(member, "a stat's name", cx)?;
                    find("stat", name, defs.find_stat(name), cx)
                })?);
            }
            "op" => op = Some(cx.field("op", |cx| read_op(defs, member, cx))?),
            "value" => amount = Some(cx.field("value", |cx| finite(member, cx))?),
            "source" => source = SourceId(cx.field("source", |cx| u64::from_value(member, cx))?),
            "needs" => needs = cx.field("needs", |cx| read_tags(defs, member, cx))?,
            "unless" => unless = cx.field("unless", |cx| read_tags(defs, member, cx))?,
            "until" => until = Some(cx.field("until", |cx| u64::from_value(member, cx))?),
            _ => cx.unknown_field("Modifier", name),
        }
    }
    let missing = |field| cx.error(ReflectErrorKind::MissingField { field });
    let stat = stat.ok_or_else(|| missing("stat"))?;
    let op = op.ok_or_else(|| missing("op"))?;
    let amount = amount.ok_or_else(|| missing("value"))?;
    let modifier = Modifier::new(stat, op, amount, source);
    Ok(ReadModifier {
        id,
        modifier: modifier.when(needs).unless(unless),
        until,
    })
}

/// How a modifier applies: `"Flat"`, `"Percent"`, `"Multiply"` or
/// `{"Group": "<group>"}`.
fn read_op(
    defs: &StatDefs,
    value: &Value,
    cx: &mut ReflectContext<'_>,
) -> Result<Op, ReflectError> {
    const EXPECTED: &str = "`\"Flat\"`, `\"Percent\"`, `\"Multiply\"` or `{\"Group\": \"<name>\"}`";
    let unknown = |cx: &ReflectContext<'_>, found: &str| {
        cx.error(ReflectErrorKind::UnknownVariant {
            type_name: "Op",
            found: found.to_string(),
            variants: &["Flat", "Percent", "Multiply", "Group"],
        })
    };
    match value {
        Value::String(name) => match name.as_str() {
            "Flat" => Ok(Op::Flat),
            "Percent" => Ok(Op::Percent),
            "Multiply" => Ok(Op::Multiply),
            _ => Err(unknown(cx, name)),
        },
        Value::Object(members) => match members.as_slice() {
            [(name, group)] if name == "Group" => cx.field("Group", |cx| {
                let name = text(group, "a stacking group's name", cx)?;
                find("stacking group", name, defs.find_group(name), cx).map(Op::Group)
            }),
            [(name, _)] => Err(unknown(cx, name)),
            _ => Err(cx.expected(EXPECTED, value)),
        },
        _ => Err(cx.expected(EXPECTED, value)),
    }
}

/// The tags that `value`, an array, names.
fn read_tags(
    defs: &StatDefs,
    value: &Value,
    cx: &mut ReflectContext<'_>,
) -> Result<Tags, ReflectError> {
    let Value::Array(names) = value else {
        return Err(cx.expected("an array of tags' names", value));
    };
    let mut tags = Tags::NONE;
    for (index, name) in names.iter().enumerate() {
        tags |= cx.index(index, |cx| {
            let name = text(name, "a tag's name", cx)?;
            find("stat tag", name, defs.find_tag(name), cx)
        })?;
    }
    Ok(tags)
}

/// `found`, or the error that the game has no `what` named `name`.
fn find<T>(
    what: &'static str,
    name: &str,
    found: Option<T>,
    cx: &ReflectContext<'_>,
) -> Result<T, ReflectError> {
    found.ok_or_else(|| {
        cx.error(ReflectErrorKind::UnknownName {
            what,
            name: name.to_string(),
        })
    })
}

/// A string, or the error that `expected` is not one.
fn text<'v>(
    value: &'v Value,
    expected: &'static str,
    cx: &ReflectContext<'_>,
) -> Result<&'v str, ReflectError> {
    value.as_str().ok_or_else(|| cx.expected(expected, value))
}

/// A number, which must be finite.
fn finite(value: &Value, cx: &mut ReflectContext<'_>) -> Result<f32, ReflectError> {
    let number = f32::from_value(value, cx)?;
    if number.is_finite() {
        Ok(number)
    } else {
        Err(cx.error(ReflectErrorKind::OutOfRange {
            type_name: "f32",
            value: number.to_string(),
        }))
    }
}

/// A modifier's id.
fn read_id(value: &Value, cx: &mut ReflectContext<'_>) -> Result<ModifierId, ReflectError> {
    let number = u64::from_value(value, cx)?;
    id_of(number, cx)
}

/// The id of `number`, or the error that no block gives it.
fn id_of(number: u64, cx: &ReflectContext<'_>) -> Result<ModifierId, ReflectError> {
    ModifierId::from_number(number).ok_or_else(|| {
        cx.error(ReflectErrorKind::OutOfRange {
            type_name: "ModifierId",
            value: number.to_string(),
        })
    })
}

#[cfg(test)]
mod tests;
