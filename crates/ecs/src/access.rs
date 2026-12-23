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

//! [`Access`]: the types that a system reads and writes.

use std::any::{TypeId, type_name};
use std::fmt;

use crate::{Component, Events};

/// What a system borrows from the world: the types of the components,
/// resources and events that it reads and writes, and whether it spawns.
///
/// A system is added with its access by
/// [`Schedule::add_fixed_with`](crate::Schedule::add_fixed_with) and its
/// kind. The parallel schedule
/// ([`Schedule::set_workers`](crate::Schedule::set_workers)) runs two systems
/// of a stage at the same time when their accesses don't conflict: when
/// neither writes a type that the other reads or writes, and at most one
/// spawns. A borrow that the access leaves out panics, under the serial
/// schedule too, with a message that names the type and the system.
///
/// ```
/// use nadir_core::time::Tick;
/// use nadir_ecs::{Access, Component, FixedStage, Schedule, World, for_each_mut_with};
///
/// struct Position(f32);
/// struct Velocity(f32);
/// impl Component for Position {}
/// impl Component for Velocity {}
///
/// let mut schedule = Schedule::new();
/// schedule.add_fixed_with(
///     FixedStage::Movement,
///     "move",
///     |world, tick| {
///         let velocity = world.read::<Velocity>();
///         for_each_mut_with(&mut world.write::<Position>(), &velocity, |_, p, v| {
///             p.0 += v.0 * tick.dt;
///         });
///     },
///     Access::new().reads::<Velocity>().writes::<Position>(),
/// );
/// let listed = schedule.describe().next().map(|system| system.to_string());
/// assert_eq!(
///     listed.as_deref(),
///     Some("tick  Movement: move [reads Velocity; writes Position]")
/// );
/// ```
///
/// # What to declare
///
/// - Everything the system borrows, and what its run condition does.
///   Writing a type covers reading it.
/// - A resource that the system changes through a shared borrow, as a
///   `Mutex` or an atomic inside it allows, as one it writes. Nothing checks
///   this.
/// - Spawning, by [`World::commands`](crate::World::commands). The other
///   commands need no access: each system's are kept apart, and made in the
///   systems' order. Asking how many entities there are, or for their list,
///   counts as spawning, since the answer depends on who has spawned.
///
/// A system with an access may run on any thread. One that needs the main
/// thread, or a `thread_local!` that others share, must be added without
/// one, and then runs alone, on the thread that runs the schedule.
///
/// Two accesses are equal (`==`) when they list the same types in the same
/// order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Access {
    uses: Vec<Use>,
    spawns: bool,
}

/// A type that a system borrows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Use {
    kind: Kind,
    type_id: TypeId,
    name: &'static str,
    writes: bool,
}

/// What a type is to the world. A type may be both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Component,
    Resource,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Component => "component",
            Self::Resource => "resource",
        })
    }
}

impl Access {
    /// The access of a system that borrows nothing.
    pub const fn new() -> Self {
        Self {
            uses: Vec::new(),
            spawns: false,
        }
    }

    /// Adds the components of type `T`, to read.
    #[must_use]
    pub fn reads<T: Component>(self) -> Self {
        self.with::<T>(Kind::Component, false)
    }

    /// Adds the components of type `T`, to read and change.
    #[must_use]
    pub fn writes<T: Component>(self) -> Self {
        self.with::<T>(Kind::Component, true)
    }

    /// Adds the resource of type `R`, to read.
    #[must_use]
    pub fn reads_resource<R: 'static>(self) -> Self {
        self.with::<R>(Kind::Resource, false)
    }

    /// Adds the resource of type `R`, to read and change.
    #[must_use]
    pub fn writes_resource<R: 'static>(self) -> Self {
        self.with::<R>(Kind::Resource, true)
    }

    /// Adds the events of type `T`, to read: the resource
    /// [`Events<T>`](Events).
    #[must_use]
    pub fn reads_events<T: 'static>(self) -> Self {
        self.reads_resource::<Events<T>>()
    }

    /// Adds the events of type `T`, to send and read. Two systems that send
    /// one type run one after the other, so its events keep their order.
    #[must_use]
    pub fn sends_events<T: 'static>(self) -> Self {
        self.writes_resource::<Events<T>>()
    }

    /// Adds spawning entities, and asking how many there are. Two systems
    /// that spawn run one after the other, so each entity gets the id that
    /// the serial schedule gives it.
    #[must_use]
    pub fn spawns(mut self) -> Self {
        self.spawns = true;
        self
    }

    fn with<T: 'static>(mut self, kind: Kind, writes: bool) -> Self {
        let type_id = TypeId::of::<T>();
        match self.find(kind, type_id) {
            Some(place) => self.uses[place].writes |= writes,
            None => self.uses.push(Use {
                kind,
                type_id,
                name: type_name::<T>(),
                writes,
            }),
        }
        self
    }

    fn find(&self, kind: Kind, type_id: TypeId) -> Option<usize> {
        self.uses
            .iter()
            .position(|it| it.kind == kind && it.type_id == type_id)
    }

    /// Whether it covers a borrow of `type_id`, to change it if `writes`.
    pub(crate) fn covers(&self, kind: Kind, type_id: TypeId, writes: bool) -> bool {
        self.find(kind, type_id)
            .is_some_and(|place| self.uses[place].writes || !writes)
    }

    /// Whether it covers spawning.
    pub(crate) fn covers_spawning(&self) -> bool {
        self.spawns
    }

    /// Whether two systems with these accesses must run one after the other.
    pub(crate) fn conflicts_with(&self, other: &Self) -> bool {
        self.spawns && other.spawns
            || self.uses.iter().any(|mine| {
                other
                    .find(mine.kind, mine.type_id)
                    .is_some_and(|place| mine.writes || other.uses[place].writes)
            })
    }
}

impl fmt::Display for Access {
    /// Lists the types by their names without their modules, as in `reads
    /// Velocity; writes Position; spawns`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut separator = "";
        for (verb, writes) in [("reads", false), ("writes", true)] {
            let mut names = self.uses.iter().filter(|it| it.writes == writes);
            if let Some(first) = names.next() {
                write!(f, "{separator}{verb} {}", short(first.name))?;
                for next in names {
                    write!(f, ", {}", short(next.name))?;
                }
                separator = "; ";
            }
        }
        if self.spawns {
            write!(f, "{separator}spawns")?;
            separator = "; ";
        }
        if separator.is_empty() {
            f.write_str("nothing")?;
        }
        Ok(())
    }
}

/// A type's name without the modules of its parts: `Events<Hit>` for
/// `nadir_ecs::events::Events<game::Hit>`.
fn short(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    // Where the word being read starts in `out`.
    let mut word = 0;
    for c in name.chars() {
        if c == ':' {
            out.truncate(word);
            continue;
        }
        out.push(c);
        if !c.is_alphanumeric() && c != '_' {
            word = out.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct A;
    impl Component for A {}
    struct B;
    impl Component for B {}

    #[test]
    fn two_accesses_conflict_when_one_writes_what_the_other_uses() {
        let read = || Access::new().reads::<A>();
        let write = || Access::new().writes::<A>();
        for (one, other, conflict) in [
            (Access::new(), Access::new(), false),
            (Access::new(), write(), false),
            (read(), read(), false),
            (read(), write(), true),
            (write(), write(), true),
            (write(), Access::new().writes::<B>(), false),
            // A type is a component and a resource apart.
            (write(), Access::new().writes_resource::<A>(), false),
            (
                Access::new().reads_resource::<A>(),
                Access::new().writes_resource::<A>(),
                true,
            ),
            (
                Access::new().reads_events::<A>(),
                Access::new().reads_events::<A>(),
                false,
            ),
            (
                Access::new().reads_events::<A>(),
                Access::new().sends_events::<A>(),
                true,
            ),
            (Access::new().spawns(), Access::new().spawns(), true),
            (Access::new().spawns(), write(), false),
            // The type that conflicts is not the first of either.
            (
                read().reads::<B>(),
                Access::new().reads_resource::<A>().writes::<B>(),
                true,
            ),
        ] {
            assert_eq!(one.conflicts_with(&other), conflict, "{one} and {other}");
            assert_eq!(other.conflicts_with(&one), conflict, "{other} and {one}");
        }
    }

    #[test]
    fn writing_covers_reading_in_either_order() {
        let (component, a, b) = (Kind::Component, TypeId::of::<A>(), TypeId::of::<B>());
        let read = Access::new().reads::<A>();
        assert!(read.covers(component, a, false));
        assert!(!read.covers(component, a, true));
        assert!(!read.covers(component, b, false));
        assert!(!read.covers(Kind::Resource, a, false));
        for both in [
            Access::new().reads::<A>().writes::<A>(),
            Access::new().writes::<A>().reads::<A>(),
        ] {
            assert_eq!(both, Access::new().writes::<A>());
            assert!(both.covers(component, a, false) && both.covers(component, a, true));
        }
    }

    #[test]
    fn an_access_lists_its_types_without_their_modules() {
        assert_eq!(Access::new().to_string(), "nothing");
        assert_eq!(Access::new().spawns().to_string(), "spawns");
        let access = Access::new()
            .writes::<B>()
            .reads::<A>()
            .sends_events::<A>()
            .reads_resource::<Vec<(A, std::time::Duration)>>()
            .spawns();
        assert_eq!(
            access.to_string(),
            "reads A, Vec<(A, Duration)>; writes B, Events<A>; spawns"
        );
    }
}
