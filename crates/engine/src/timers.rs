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

//! Saved timers (roadmap M14.1, ADR-0121): the [`Timers`] resource, which
//! schedules a game's work by tick, once or repeating, keyed by a reflected
//! value of the game's ([`TimerKey`]); the engine's system that turns the
//! timers that come due into [`TimerFired`] events; and the timers' place
//! in saves, which name each timer's entity by its
//! [`SaveId`](nadir_scene::SaveId).

use std::any::{Any, TypeId};
use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::collections::binary_heap::PeekMut;
use std::fmt;
use std::mem;
use std::num::NonZeroU64;

use nadir_core::log::debug;
use nadir_core::time::Tick;
use nadir_ecs::{Entity, Events, World};
use nadir_scene::{
    FieldInfo, FromValue, Reflect, ReflectContext, ReflectError, ReflectErrorKind, ReflectKind,
    TypeRegistry, Value,
};

use crate::{EntityGroups, entity_stats};

/// What a game's timers are keyed by: a reflected value of the game's, such
/// as a kind of timer and the entity it is for. The key comes back in the
/// timer's [`TimerFired`], to say what to do, and names the timers that
/// [`Timers::cancel`] drops.
///
/// [`App::add_timers`](crate::App::add_timers) adds a key type. Its
/// [`FromValue::TYPE_NAME`] names its timers in a save, so two key types
/// need two names. Cloning a key should allocate nothing, so that firing a
/// timer allocates nothing: an enum, numbers and entities, not a `String`.
///
/// ```
/// use nadir::prelude::*;
///
/// nadir::scene::reflect_enum! {
///     /// What a ship waits for.
///     #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
///     pub enum Wait { #[default] Cooldown, Repaired }
/// }
///
/// nadir::scene::reflect_struct! {
///     /// A ship's timer.
///     #[derive(Clone, Copy, Debug, Default, PartialEq)]
///     pub struct ShipTimer {
///         pub wait: Wait,
///         pub ship: Option<Entity>,
///     }
/// }
///
/// impl TimerKey for ShipTimer {
///     fn entity(&self) -> Option<Entity> {
///         self.ship
///     }
/// }
/// ```
pub trait TimerKey: FromValue + Clone + PartialEq + Send + Sync {
    /// The entity the timer is for, if any: `None` by default, for a timer
    /// of no entity.
    ///
    /// A timer whose entity is despawned is dropped when it comes due,
    /// without firing, and one whose entity's group is stopped
    /// ([`Groups`](crate::Groups)) waits. A save leaves out a timer whose
    /// entity has no [`SaveId`](nadir_scene::SaveId), as it leaves out the
    /// entity. A key's [`Entity`] is written in a save as its entity's save
    /// id, and read back as the entity of that id, as every reflected
    /// [`Entity`] is.
    fn entity(&self) -> Option<Entity> {
        None
    }
}

/// A timer that came due: an event of each key type the game added
/// ([`App::add_timers`](crate::App::add_timers)). The engine's system
/// `nadir::timers` sends it, first in the tick's `Gameplay` stage, so the
/// game's systems after it in the tick, and the frame's, see it.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TimerFired<K> {
    /// The timer's key.
    pub key: K,
    /// The tick of the timers' clock ([`Timers::tick`]) the timer was due
    /// at: the tick it fires in, unless the save it was loaded from had it
    /// due before the save's clock.
    pub tick: u64,
}

/// The game's timers: a resource of every [`App`](crate::App), which
/// schedules work by tick, once or repeating, keyed by values of the game's
/// ([`TimerKey`]).
///
/// - **The clock.** The timers count ticks of their own
///   ([`Timers::tick`]): one for each tick that runs while the game is not
///   paused, counted as the tick starts, before its `Input` stage, so that
///   every system of a tick reads the same. So the timers pause with the
///   game, and a load puts the clock back where the save had it.
/// - **Scheduling.** [`Timers::schedule_in`] fires a timer once, a number
///   of ticks after this one; [`Timers::schedule_every`] fires one every
///   period, the first a period after this tick, until it is cancelled. A
///   wait or a period of 0 counts as 1: the soonest a timer fires is the
///   tick after the one that scheduled it, from whichever stage. A
///   repeating timer is next due at its last due tick plus its period, so it
///   never drifts.
/// - **Firing.** The engine's system `nadir::timers`, first in each tick's
///   `Gameplay` stage, sends a [`TimerFired`] for each timer due, by due
///   tick, then in the order they were scheduled; one key type after
///   another, in the order the game added them. It does not run while the
///   game is paused. A timer whose entity ([`TimerKey::entity`]) is
///   despawned is dropped then, without firing.
/// - **Waiting.** While an entity's group is stopped
///   ([`Groups`](crate::Groups)), `nadir::timers` puts the timers of the
///   entity off by a tick each tick, before it fires any. So each has as long
///   to go once the group runs as it had when the group stopped. A timer of
///   no entity runs on.
/// - **Cancelling.** [`Timers::cancel`] drops every timer of a key.
/// - **Saving.** Once the game adds a key type, saves keep the clock and the
///   timers ([`Saves`](crate::Saves)): each key written through
///   reflection, its entity as the entity's
///   [`SaveId`](nadir_scene::SaveId). A timer whose entity has no save id,
///   or is despawned, is left out, as the entity is. A load replaces the
///   timers with the save's, so those scheduled since the save are dropped,
///   with those that the enter systems of the save's level scheduled. A
///   load of a save without timers, such as one written before the game
///   added a key type, leaves the timers as they are.
///
/// Each key type's timers are a binary heap (a tree kept in an array whose
/// top is the soonest timer): scheduling a timer and firing one take time
/// logarithmic in that type's timers, and cancelling takes time linear in
/// them. Once each heap and each type's event buffers have grown to the
/// most they held, none of it allocates, if cloning a key does not.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::prelude::*;
///
/// nadir::scene::reflect_enum! {
///     /// What a game waits for.
///     #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
///     pub enum Next { #[default] Wave, Dawn }
/// }
///
/// impl TimerKey for Next {}
///
/// /// How many waves have come.
/// #[derive(Default)]
/// struct Waves(usize);
///
/// /// Counts the waves whose timers fired this tick.
/// fn count_waves(world: &World, _tick: &Tick) {
///     let fired = world.resource::<Events<TimerFired<Next>>>();
///     let waves = fired.tick_events().iter().filter(|fired| fired.key == Next::Wave);
///     world.resource_mut::<Waves>().0 += waves.count();
/// }
///
/// let mut app = App::new(Config::default())
///     .add_timers::<Next>()
///     .insert_resource(Waves::default())
///     .add_fixed_system(FixedStage::Gameplay, "count_waves", count_waves);
/// {
///     let mut timers = app.world().resource_mut::<Timers>();
///     timers.schedule_every(120, Next::Wave);
///     timers.schedule_in(300, Next::Dawn);
///     // Dawn comes later: it is called off.
///     assert_eq!(timers.cancel(&Next::Dawn), 1);
/// }
/// for _ in 0..240 {
///     app.update(Duration::from_nanos(16_666_667), &[]);
/// }
/// assert_eq!(app.world().resource::<Timers>().tick(), 240);
/// assert_eq!(app.world().resource::<Waves>().0, 2, "a wave at ticks 120 and 240");
/// ```
pub struct Timers {
    /// The timers' clock.
    tick: u64,
    /// The sequence number the next timer scheduled gets.
    next_sequence: u64,
    /// The timers of each key type, in the order the game added the types.
    queues: Vec<Box<dyn Queue>>,
}

impl Timers {
    /// No timers, of no key type, at tick 0.
    pub(crate) fn new() -> Self {
        Self {
            tick: 0,
            next_sequence: 0,
            queues: Vec::new(),
        }
    }

    /// The timers' clock: how many ticks have run while the game was not
    /// paused, this one included. 0 before the first tick.
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// How many timers wait, of every key type, counting those whose entity
    /// was despawned until they come due and are dropped.
    pub fn len(&self) -> usize {
        self.queues.iter().map(|queue| queue.len()).sum()
    }

    /// Whether no timer waits.
    pub fn is_empty(&self) -> bool {
        self.queues.iter().all(|queue| queue.len() == 0)
    }

    /// Fires `key` once, `ticks` ticks after this one: in the `Gameplay`
    /// stage of the tick when [`Timers::tick`] is this tick's plus `ticks`.
    /// A wait of 0 counts as 1. Returns that tick.
    ///
    /// # Panics
    ///
    /// If the game did not add the key type `K`
    /// ([`App::add_timers`](crate::App::add_timers)).
    pub fn schedule_in<K: TimerKey>(&mut self, ticks: u64, key: K) -> u64 {
        self.schedule(ticks, None, key)
    }

    /// Fires `key` every `period` ticks, from `period` ticks after this one,
    /// until [`Timers::cancel`] drops it. A period of 0 counts as 1. Returns
    /// the tick it is first due at.
    ///
    /// # Panics
    ///
    /// If the game did not add the key type `K`
    /// ([`App::add_timers`](crate::App::add_timers)).
    pub fn schedule_every<K: TimerKey>(&mut self, period: u64, key: K) -> u64 {
        let period = NonZeroU64::new(period).unwrap_or(NonZeroU64::MIN);
        self.schedule(period.get(), Some(period), key)
    }

    /// Drops every timer whose key equals `key`, once or repeating, and
    /// returns how many it dropped. It takes time linear in the timers of
    /// the key type.
    ///
    /// # Panics
    ///
    /// If the game did not add the key type `K`
    /// ([`App::add_timers`](crate::App::add_timers)).
    pub fn cancel<K: TimerKey>(&mut self, key: &K) -> usize {
        let heap = &mut self.queue::<K>().heap;
        let before = heap.len();
        heap.retain(|timer| timer.key != *key);
        before - heap.len()
    }

    /// Schedules `key`, due `wait` ticks from now, at least 1, and every
    /// `every` ticks after if it repeats; returns the tick it is due at.
    fn schedule<K: TimerKey>(&mut self, wait: u64, every: Option<NonZeroU64>, key: K) -> u64 {
        let due = self.tick.saturating_add(wait.max(1));
        let sequence = self.next_sequence;
        self.next_sequence = self.next_sequence.saturating_add(1);
        self.queue::<K>().heap.push(Timer {
            due,
            sequence,
            every,
            key,
        });
        due
    }

    /// The timers of the key type `K`.
    ///
    /// # Panics
    ///
    /// If the game did not add `K`.
    fn queue<K: TimerKey>(&mut self) -> &mut KeyQueue<K> {
        self.queues
            .iter_mut()
            .find_map(|queue| queue.as_any_mut().downcast_mut::<KeyQueue<K>>())
            .unwrap_or_else(|| {
                panic!(
                    "the timer key type `{name}` was not added: call `App::add_timers::<{name}>()`",
                    name = K::TYPE_NAME
                )
            })
    }

    /// Moves the clock on by a tick: as a tick that moves the world starts.
    pub(crate) fn advance(&mut self) {
        self.tick = self.tick.saturating_add(1);
    }

    /// Reads the timers of each key type in `value`, an object of the key
    /// types' names, into the lists of the types.
    fn read_lists(
        &mut self,
        value: &Value,
        cx: &mut ReflectContext<'_>,
    ) -> Result<(), ReflectError> {
        let Value::Object(lists) = value else {
            return Err(cx.expected("an object of the timers of each key type", value));
        };
        for (name, list) in lists {
            let Some(queue) = self.queues.iter_mut().find(|queue| queue.name() == name) else {
                return Err(cx.error(ReflectErrorKind::UnknownName {
                    what: "timer key type the game added",
                    name: name.clone(),
                }));
            };
            cx.key(name, |cx| queue.read(list, cx))?;
        }
        Ok(())
    }
}

impl fmt::Debug for Timers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let waiting: Vec<(&str, usize)> = self
            .queues
            .iter()
            .map(|queue| (queue.name(), queue.len()))
            .collect();
        f.debug_struct("Timers")
            .field("tick", &self.tick)
            .field("next_sequence", &self.next_sequence)
            .field("waiting", &waiting)
            .finish()
    }
}

/// [`Timers`] are written as `{"tick": t, "next_sequence": s, "timers":
/// {"<key type>": [<timer>, ...], ...}}`, each timer as `{"due": d,
/// "sequence": s, "every": p, "key": <key>}`, `every` only for a repeating
/// one, by due tick, then by sequence. A key type with no timers to write
/// is left out. Writing a save, with the save's ids in the context
/// ([`ReflectContext::save_ids`]), leaves out each timer whose entity has
/// no save id.
///
/// Reading one needs the game's key types in the context, which the
/// engine's contexts give ([`reflect_context`](crate::reflect_context),
/// [`loading_context`](crate::loading_context)). A key type the game did
/// not add, a timer without its `due`, `sequence` or `key`, or a period of
/// 0 is an error. A member left out keeps its default, as for a struct. A
/// timer due before the clock fires in the next tick.
impl Reflect for Timers {
    fn type_name(&self) -> &'static str {
        Self::TYPE_NAME
    }

    fn kind(&self) -> ReflectKind {
        ReflectKind::Primitive
    }

    fn fields(&self) -> &'static [FieldInfo] {
        &[]
    }

    fn field(&self, _index: usize) -> Option<&dyn Reflect> {
        None
    }

    fn field_mut(&mut self, _index: usize) -> Option<&mut dyn Reflect> {
        None
    }

    fn to_value(&self, cx: &mut ReflectContext<'_>) -> Value {
        let tick = cx.field("tick", |cx| self.tick.to_value(cx));
        let next_sequence = cx.field("next_sequence", |cx| self.next_sequence.to_value(cx));
        let lists = cx.field("timers", |cx| {
            let mut lists = Vec::new();
            for queue in &self.queues {
                if let Some(list) = cx.key(queue.name(), |cx| queue.write(cx)) {
                    lists.push((queue.name().to_string(), list));
                }
            }
            lists
        });
        Value::Object(vec![
            ("tick".to_string(), tick),
            ("next_sequence".to_string(), next_sequence),
            ("timers".to_string(), Value::Object(lists)),
        ])
    }

    fn apply_value(
        &mut self,
        value: &Value,
        cx: &mut ReflectContext<'_>,
    ) -> Result<(), ReflectError> {
        *self = Self::from_value(value, cx)?;
        Ok(())
    }
}

impl FromValue for Timers {
    const TYPE_NAME: &'static str = "Timers";

    fn from_value(value: &Value, cx: &mut ReflectContext<'_>) -> Result<Self, ReflectError> {
        let Value::Object(members) = value else {
            return Err(cx.expected("an object", value));
        };
        let queues: Vec<Box<dyn Queue>> = match cx.resource::<TimerKeys>() {
            Some(keys) => keys.types.iter().map(|key| (key.empty)()).collect(),
            None => {
                return Err(cx.error(ReflectErrorKind::NoContext {
                    needs: "the game's timer key types, to read timers",
                }));
            }
        };
        let mut timers = Self {
            tick: 0,
            next_sequence: 0,
            queues,
        };
        for (name, member) in members {
            match name.as_str() {
                "tick" => timers.tick = cx.field("tick", |cx| u64::from_value(member, cx))?,
                "next_sequence" => {
                    timers.next_sequence =
                        cx.field("next_sequence", |cx| u64::from_value(member, cx))?;
                }
                "timers" => cx.field("timers", |cx| timers.read_lists(member, cx))?,
                _ => cx.unknown_field(Self::TYPE_NAME, name),
            }
        }
        // Each timer scheduled from here on comes after every one read.
        let read = timers.queues.iter().map(|queue| queue.sequences_end());
        timers.next_sequence = read.fold(timers.next_sequence, u64::max);
        Ok(timers)
    }
}

/// One timer of the key type `K`.
#[derive(Debug)]
struct Timer<K> {
    /// The tick of the timers' clock it is due at.
    due: u64,
    /// Its place in the order the timers were scheduled: the first is 0.
    sequence: u64,
    /// Its period, if it repeats.
    every: Option<NonZeroU64>,
    /// Its key.
    key: K,
}

// A timer's place in its heap: by due tick, then by sequence, the soonest
// greatest, as `BinaryHeap` keeps its greatest on top. Each timer has a
// sequence of its own, so no two timers compare equal, and their keys
// play no part.
impl<K> Ord for Timer<K> {
    fn cmp(&self, other: &Self) -> Ordering {
        (other.due, other.sequence).cmp(&(self.due, self.sequence))
    }
}

impl<K> PartialOrd for Timer<K> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<K> PartialEq for Timer<K> {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl<K> Eq for Timer<K> {}

/// The tick a repeating timer due at `due`, every `period` ticks, is next
/// due at, after firing in `tick`: its first due tick after `tick` on its
/// grid of periods from `due`, so that it neither drifts nor fires twice in
/// one tick. `None` past the last tick the clock can reach.
fn next_due(due: u64, period: NonZeroU64, tick: u64) -> Option<u64> {
    let period = period.get();
    let periods = (tick.saturating_sub(due) / period).checked_add(1)?;
    due.checked_add(periods.checked_mul(period)?)
}

/// The timers of one key type, behind [`Timers`]' list of them, which holds
/// every type's.
trait Queue: Send + Sync {
    /// The key type's name, which names its timers in a save.
    fn name(&self) -> &'static str;

    /// How many timers wait.
    fn len(&self) -> usize;

    /// Puts off by a tick each timer whose entity `sleeps`.
    fn postpone(&mut self, sleeps: &dyn Fn(Entity) -> bool);

    /// Sends a [`TimerFired`] for each timer due at `tick` or before, by
    /// due tick, then by sequence, and drops those of despawned entities.
    fn fire(&mut self, tick: u64, world: &World);

    /// The timers to save, as a list: none if there are none.
    fn write(&self, cx: &mut ReflectContext<'_>) -> Option<Value>;

    /// Adds the timers of the list `value`.
    fn read(&mut self, value: &Value, cx: &mut ReflectContext<'_>) -> Result<(), ReflectError>;

    /// The sequence after the largest of the timers, or 0 if there are
    /// none.
    fn sequences_end(&self) -> u64;

    /// The queue, to find it by its type.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// The timers of the key type `K`.
struct KeyQueue<K> {
    heap: BinaryHeap<Timer<K>>,
}

impl<K: TimerKey> Queue for KeyQueue<K> {
    fn name(&self) -> &'static str {
        K::TYPE_NAME
    }

    fn len(&self) -> usize {
        self.heap.len()
    }

    fn postpone(&mut self, sleeps: &dyn Fn(Entity) -> bool) {
        let sleeps = |timer: &Timer<K>| timer.key.entity().is_some_and(sleeps);
        if !self.heap.iter().any(sleeps) {
            return;
        }
        // Made into a heap again in the same buffer, in linear time.
        let mut timers = mem::take(&mut self.heap).into_vec();
        for timer in timers.iter_mut().filter(|timer| sleeps(timer)) {
            timer.due = timer.due.saturating_add(1);
        }
        self.heap = BinaryHeap::from(timers);
    }

    fn fire(&mut self, tick: u64, world: &World) {
        if self.heap.peek().is_none_or(|timer| timer.due > tick) {
            return;
        }
        let mut events = world.resource_mut::<Events<TimerFired<K>>>();
        while let Some(mut timer) = self.heap.peek_mut() {
            if timer.due > tick {
                break;
            }
            if timer
                .key
                .entity()
                .is_some_and(|entity| !world.is_alive(entity))
            {
                PeekMut::pop(timer);
                continue;
            }
            events.send(TimerFired {
                key: timer.key.clone(),
                tick: timer.due,
            });
            match timer
                .every
                .and_then(|every| next_due(timer.due, every, tick))
            {
                // Moved down the heap as `timer` is dropped.
                Some(next) => timer.due = next,
                None => {
                    PeekMut::pop(timer);
                }
            }
        }
    }

    fn write(&self, cx: &mut ReflectContext<'_>) -> Option<Value> {
        let mut saved: Vec<&Timer<K>> = match cx.save_ids() {
            // A save keeps the timers of the entities it keeps.
            Some(ids) => self
                .heap
                .iter()
                .filter(|timer| {
                    timer
                        .key
                        .entity()
                        .is_none_or(|entity| ids.id(entity).is_some())
                })
                .collect(),
            None => self.heap.iter().collect(),
        };
        let left_out = self.heap.len() - saved.len();
        if left_out > 0 {
            debug!(
                "{left_out} timers of `{}` are left out of the save: their entities are \
                 despawned or have no save id",
                K::TYPE_NAME
            );
        }
        if saved.is_empty() {
            return None;
        }
        saved.sort_unstable_by_key(|timer| (timer.due, timer.sequence));
        let timers = saved
            .into_iter()
            .enumerate()
            .map(|(index, timer)| cx.index(index, |cx| timer_value(timer, cx)))
            .collect();
        Some(Value::Array(timers))
    }

    fn read(&mut self, value: &Value, cx: &mut ReflectContext<'_>) -> Result<(), ReflectError> {
        let Value::Array(list) = value else {
            return Err(cx.expected("an array of timers", value));
        };
        let mut timers = Vec::with_capacity(list.len());
        for (index, timer) in list.iter().enumerate() {
            timers.push(cx.index(index, |cx| read_timer::<K>(timer, cx))?);
        }
        self.heap.extend(timers);
        Ok(())
    }

    fn sequences_end(&self) -> u64 {
        self.heap
            .iter()
            .map(|timer| timer.sequence.saturating_add(1))
            .max()
            .unwrap_or(0)
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// `timer` as `{"due": d, "sequence": s, "every": p, "key": <key>}`.
fn timer_value<K: TimerKey>(timer: &Timer<K>, cx: &mut ReflectContext<'_>) -> Value {
    let mut members = vec![
        ("due".to_string(), timer.due.to_value(cx)),
        ("sequence".to_string(), timer.sequence.to_value(cx)),
    ];
    if let Some(every) = timer.every {
        members.push(("every".to_string(), every.get().to_value(cx)));
    }
    let key = cx.field("key", |cx| timer.key.to_value(cx));
    members.push(("key".to_string(), key));
    Value::Object(members)
}

/// A timer of the key type `K` read from `value`.
fn read_timer<K: TimerKey>(
    value: &Value,
    cx: &mut ReflectContext<'_>,
) -> Result<Timer<K>, ReflectError> {
    let Value::Object(members) = value else {
        return Err(cx.expected("a timer, an object", value));
    };
    let (mut due, mut sequence, mut every, mut key) = (None, None, None, None);
    for (name, member) in members {
        match name.as_str() {
            "due" => due = Some(cx.field("due", |cx| u64::from_value(member, cx))?),
            "sequence" => sequence = Some(cx.field("sequence", |cx| u64::from_value(member, cx))?),
            "every" => every = Some(cx.field("every", |cx| period(member, cx))?),
            "key" => key = Some(cx.field("key", |cx| K::from_value(member, cx))?),
            _ => cx.unknown_field(Timers::TYPE_NAME, name),
        }
    }
    let missing = |field| cx.error(ReflectErrorKind::MissingField { field });
    Ok(Timer {
        due: due.ok_or_else(|| missing("due"))?,
        sequence: sequence.ok_or_else(|| missing("sequence"))?,
        every,
        key: key.ok_or_else(|| missing("key"))?,
    })
}

/// A repeating timer's period read from `value`: at least 1.
fn period(value: &Value, cx: &mut ReflectContext<'_>) -> Result<NonZeroU64, ReflectError> {
    let period = u64::from_value(value, cx)?;
    NonZeroU64::new(period).ok_or_else(|| {
        cx.error(ReflectErrorKind::OutOfRange {
            type_name: "NonZeroU64",
            value: period.to_string(),
        })
    })
}

/// The key types the game added, in order: a resource of every
/// [`App`](crate::App), which the engine's reflect contexts carry, so that
/// reading a save's [`Timers`] makes the list of each type.
pub(crate) struct TimerKeys {
    types: Vec<KeyType>,
}

/// One key type the game added.
#[derive(Clone, Copy)]
struct KeyType {
    /// Its reflected name.
    name: &'static str,
    /// The type.
    type_id: TypeId,
    /// Makes an empty list of its timers.
    empty: fn() -> Box<dyn Queue>,
}

impl TimerKeys {
    /// No key types.
    pub(crate) fn new() -> Self {
        Self { types: Vec::new() }
    }
}

/// An empty list of timers of the key type `K`.
fn empty<K: TimerKey>() -> Box<dyn Queue> {
    Box::new(KeyQueue::<K> {
        heap: BinaryHeap::new(),
    })
}

/// Adds the key type `K` to `world`, which has an [`App`](crate::App)'s
/// resources: to its [`TimerKeys`], with a list of timers in its
/// [`Timers`] and the event [`TimerFired<K>`], and [`Timers`] to the types
/// that saves keep. Adding it again does nothing.
///
/// # Panics
///
/// If another key type has the same name.
pub(crate) fn add<K: TimerKey>(world: &mut World) {
    {
        let mut keys = world.resource_mut::<TimerKeys>();
        if let Some(known) = keys.types.iter().find(|known| known.name == K::TYPE_NAME) {
            assert!(
                known.type_id == TypeId::of::<K>(),
                "two timer key types are named `{}`: rename one of them",
                K::TYPE_NAME
            );
            return;
        }
        keys.types.push(KeyType {
            name: K::TYPE_NAME,
            type_id: TypeId::of::<K>(),
            empty: empty::<K>,
        });
    }
    world.resource_mut::<Timers>().queues.push(empty::<K>());
    world.add_event::<TimerFired<K>>();
    world
        .resource_mut::<TypeRegistry>()
        .register_saved_resource::<Timers>();
}

/// The engine's system `nadir::timers`, first in each tick's `Gameplay`
/// stage while the game is not paused: puts off the timers of the entities of
/// stopped groups, with the modifiers that they end, then sends a
/// [`TimerFired`] for each timer due, of each key type in turn.
pub(crate) fn fire(world: &World, _tick: &Tick) {
    let mut timers = world.resource_mut::<Timers>();
    let timers = &mut *timers;
    let groups = EntityGroups::new(world);
    if groups.any_stopped() {
        // Not those of the dead, which count as the main group's: they are
        // dropped as they come due.
        let sleeps = |entity| world.is_alive(entity) && !groups.is_running(entity);
        for queue in &mut timers.queues {
            queue.postpone(&sleeps);
        }
        entity_stats::postpone(world, &groups);
    }
    for queue in &mut timers.queues {
        queue.fire(timers.tick, world);
    }
}

#[cfg(test)]
mod tests;
