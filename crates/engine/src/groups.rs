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

//! Groups of entities (roadmap M18.4, ADR-0144): [`Group`], the group an
//! entity is in; [`Groups`], which says of each group whether it runs and
//! whether it is drawn, and takes the levels to load into one; and
//! [`EntityGroups`], with which a system asks about an entity's group.

use std::fmt;

use nadir_ecs::{Component, Entity, Read, Res, World};

use crate::Parent;
use crate::glue::MOST_PARENTS;

nadir_scene::reflect_newtype! {
    /// The group an entity is in, by its number: a part of the world that
    /// [`Groups`] can stop, hide or both, such as a campaign map while one of
    /// its battles is fought. There are 65,536, and 0 is the main group,
    /// [`Group::MAIN`].
    ///
    /// An entity without one is in the group of its nearest [`Parent`] that
    /// has one, up to 8 parents away, and in the main group if none has. So a
    /// ship's turrets are in the group the ship is in, whichever that is, and
    /// in a game that uses no groups everything is in the main one.
    ///
    /// It is reflected and saved, as its number, and a prefab or a level can
    /// give it. [`load_level_into`](crate::load_level_into) gives it to what a
    /// level makes.
    ///
    /// ```
    /// use nadir::prelude::*;
    ///
    /// const BATTLE: Group = Group(1);
    ///
    /// fn raider(world: &mut World, at: Vec2) -> Entity {
    ///     world.spawn().with(Transform::at(at)).with(BATTLE).id()
    /// }
    /// ```
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct Group(pub u16);
}

impl Component for Group {}

impl Group {
    /// The main group, 0: of each entity that has no group and no parent in
    /// one.
    pub const MAIN: Self = Self(0);
}

/// Which groups of entities run, and which are drawn: a resource of every
/// [`App`](crate::App).
///
/// A game with battles on a campaign map keeps each part of its world in a
/// group of its own ([`Group`]). As a battle begins, it puts the map to sleep:
/// nothing there moves, is drawn or is heard, and no ship of the battle meets
/// one of the map. As the battle ends, it unloads the battle's group and wakes
/// the map, which goes on from where it stood (roadmap M18.4, ADR-0144).
///
/// Every group runs and is drawn until the game says otherwise. What it says
/// holds for all that is in the group, and for what joins it later, from the
/// next system that runs.
///
/// # Stopped
///
/// The engine leaves what is in a stopped group ([`Groups::stop`]) as it is:
///
/// - It does not move, steer or animate. An entity with a [`Parent`] is still
///   put where its parent is.
/// - It is out of the [`Collisions`](crate::Collisions) world, so nothing
///   meets it and no query finds it. The tile grid of its level is not in use.
///   A trigger and what is in it wait: no [`TriggerExit`](crate::TriggerExit)
///   comes as one of the two stops, and no second
///   [`TriggerEnter`](crate::TriggerEnter) if they still overlap once both run.
/// - Its requests to [`Navigation`](crate::Navigation) wait, and the paths
///   found stay.
/// - The [`Timers`](crate::Timers) that name its entities wait, and so do the
///   modifiers of their [`Stats`](crate::Stats) that expire: each has as long
///   to go once the group runs as it had.
/// - Its particles and trails stand still.
/// - Its [`AudioEmitter`](crate::AudioEmitter)s are silent.
///
/// # Hidden
///
/// What is in a hidden group ([`Groups::hide`]) goes on, but the player
/// notices nothing of it:
///
/// - Its sprites, particles and trails are not drawn, nor are the tile layers
///   and the background of its level.
/// - Its [`AudioEmitter`](crate::AudioEmitter)s are silent, and its
///   [`AudioListener`](crate::AudioListener)s and
///   [`MusicArea`](crate::MusicArea)s don't count.
///
/// The two are apart: a battle can stand still on the screen behind a menu,
/// and a galaxy can go on, unseen, while the player walks a station. A group
/// that is both stopped and hidden is asleep ([`Groups::sleep`]).
///
/// # What the engine leaves to the game
///
/// A game's own systems meet the entities of every group. One that works on
/// some that may be stopped or hidden asks [`EntityGroups`] of each, or runs
/// only in the mode that they belong to
/// ([`App::add_fixed_system_in_mode`](crate::App::add_fixed_system_in_mode)).
///
/// What is of no entity is of no group, and goes on whatever the groups do: a
/// timer whose key names no entity, a sound that a system plays at a place, the
/// zones of [`Dangers`](crate::Dangers), and the particles of
/// [`Particles::burst`](crate::Particles::burst), which
/// [`Particles::burst_in`](crate::Particles::burst_in) puts in a group.
///
/// # Levels and saves
///
/// Each group can have a level of its own, beside those of the others
/// ([`load_level_into`](crate::load_level_into)). A system can't load one
/// itself, as others may be using the world, so it asks for it here:
/// [`Groups::load_level_into`] and [`Groups::unload`].
///
/// A save keeps the group of each entity, the groups that are stopped or
/// hidden, and the level of each ([`Saves`](crate::Saves)), so a game saved in
/// a battle loads into it, with its map asleep behind it. What its loading
/// screen asks for here once those levels are there is forgotten.
///
/// A new game brings no groups of its own. The state
/// [`Loading`](nadir_scene::GameState::Loading) replaces the main group's level
/// alone, and leaves the levels of the others, and what this says of each, as
/// they are. So a game whose player can leave a battle for the main menu, and
/// begin anew there, puts its groups right as the play ends. The exit systems of
/// the battle's mode run then too, such as the one here:
///
/// ```
/// use nadir::prelude::*;
///
/// nadir::scene::reflect_enum! {
///     /// What the player does.
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     enum Scene { Map, Battle }
/// }
/// impl Mode for Scene {}
///
/// /// The group of the battle, beside the map's, the main one.
/// const BATTLE: Group = Group(1);
///
/// fn begin_battle(world: &World, change: &ModeChange<Scene>) {
///     if change.restored {
///         // A save made in a battle brings its groups back as they were.
///         return;
///     }
///     let mut groups = world.resource_mut::<Groups>();
///     groups.sleep(Group::MAIN);
///     groups.load_level_into("arena", BATTLE);
/// }
///
/// fn end_battle(world: &World, _: &ModeChange<Scene>) {
///     let mut groups = world.resource_mut::<Groups>();
///     groups.wake(Group::MAIN);
///     groups.unload(BATTLE);
/// }
///
/// let app = App::new(Config::default())
///     .add_mode(Scene::Map)
///     .on_enter_mode(Scene::Battle, "begin_battle", begin_battle)
///     .on_exit_mode(Scene::Battle, "end_battle", end_battle);
/// assert!(app.world().resource::<Groups>().is_running(BATTLE));
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Groups {
    /// The groups that don't run, in order.
    stopped: Vec<Group>,
    /// The groups that aren't drawn, in order.
    hidden: Vec<Group>,
    /// What systems asked for, to be made between ticks.
    asked: Vec<Asked>,
}

/// A load or an unload that a system asked [`Groups`] for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    /// [`Groups::load_level_into`].
    Load {
        /// The level's name.
        name: String,
        /// The group that gets it.
        group: Group,
    },
    /// [`Groups::unload`].
    Unload(Group),
}

impl Groups {
    /// Every group, but those of `stopped`, which don't run, and those of
    /// `hidden`, which aren't drawn: in any order, and some maybe twice.
    pub(crate) fn except(mut stopped: Vec<Group>, mut hidden: Vec<Group>) -> Self {
        for list in [&mut stopped, &mut hidden] {
            list.sort_unstable();
            list.dedup();
        }
        Self {
            stopped,
            hidden,
            asked: Vec::new(),
        }
    }

    /// Stops `group`: its entities stand still until [`Groups::start`].
    pub fn stop(&mut self, group: Group) {
        add(&mut self.stopped, group);
    }

    /// Lets `group` run again, from where it stopped.
    pub fn start(&mut self, group: Group) {
        take_out(&mut self.stopped, group);
    }

    /// Hides `group`: nothing of it is drawn or heard until
    /// [`Groups::show`].
    pub fn hide(&mut self, group: Group) {
        add(&mut self.hidden, group);
    }

    /// Draws `group` again.
    pub fn show(&mut self, group: Group) {
        take_out(&mut self.hidden, group);
    }

    /// Puts `group` to sleep: [`Groups::stop`] and [`Groups::hide`].
    pub fn sleep(&mut self, group: Group) {
        self.stop(group);
        self.hide(group);
    }

    /// Wakes `group`: [`Groups::start`] and [`Groups::show`].
    pub fn wake(&mut self, group: Group) {
        self.start(group);
        self.show(group);
    }

    /// Whether `group` runs.
    pub fn is_running(&self, group: Group) -> bool {
        self.stopped.binary_search(&group).is_err()
    }

    /// Whether `group` is drawn.
    pub fn is_shown(&self, group: Group) -> bool {
        self.hidden.binary_search(&group).is_err()
    }

    /// Asks for the level `name` to be loaded into `group`, as the function
    /// [`load_level_into`](crate::load_level_into) loads one.
    ///
    /// The engine does it once the tick is over, or the frame stages, or the
    /// change whose enter or exit system asked, and before the next tick: in
    /// the order asked, before a save that was asked for meanwhile, and before
    /// the change of state or of mode that waits. So a battle's enter system
    /// can ask for its arena and for an autosave, which has the arena in it.
    ///
    /// A level that can't be loaded ends [`App::run`](crate::App::run) with
    /// [`Error::Level`](crate::Error::Level), as one of the state
    /// [`Loading`](nadir_scene::GameState::Loading) does.
    pub fn load_level_into(&mut self, name: &str, group: Group) {
        self.asked.push(Asked::Load {
            name: name.to_string(),
            group,
        });
    }

    /// Asks for `group` to be unloaded, as the function
    /// [`unload_group`](crate::unload_group) does it, when
    /// [`Groups::load_level_into`] says. Ask in the exit system of a mode: a
    /// save that is asked for along with the change of mode is made by then, and
    /// has the group in it.
    pub fn unload(&mut self, group: Group) {
        self.asked.push(Asked::Unload(group));
    }

    /// The groups that don't run, in order.
    pub(crate) fn stopped(&self) -> &[Group] {
        &self.stopped
    }

    /// The groups that aren't drawn, in order.
    pub(crate) fn hidden(&self) -> &[Group] {
        &self.hidden
    }

    /// What systems asked for since the last call, in the order asked.
    pub(crate) fn take_asked(&mut self) -> Vec<Asked> {
        std::mem::take(&mut self.asked)
    }
}

/// Adds `group` to `list`, which is in order, unless it is there.
fn add(list: &mut Vec<Group>, group: Group) {
    if let Err(at) = list.binary_search(&group) {
        list.insert(at, group);
    }
}

/// Takes `group` out of `list`, which is in order, if it is there.
fn take_out(list: &mut Vec<Group>, group: Group) {
    if let Ok(at) = list.binary_search(&group) {
        list.remove(at);
    }
}

/// The groups of a world's entities, for a system to ask about each: a
/// game's own system has to leave the entities of a stopped group as they
/// are, as the engine's do ([`Groups`]).
///
/// While no group is stopped, as in a game that uses none,
/// [`EntityGroups::is_running`] says yes without a look at the entity, and so
/// does [`EntityGroups::is_shown`] while none is hidden. A system added with an
/// [`Access`](nadir_ecs::Access) names what this reads: the components
/// [`Group`] and [`Parent`], and the resource [`Groups`].
///
/// An entity that has been despawned counts as the main group's.
///
/// ```
/// use nadir::prelude::*;
///
/// /// How much fuel a ship has left.
/// struct Fuel(f32);
/// impl Component for Fuel {}
///
/// /// Each ship burns fuel, but not while its group is stopped.
/// fn burn(world: &World, tick: &Tick) {
///     let groups = EntityGroups::new(world);
///     for (ship, fuel) in world.write::<Fuel>().iter_mut() {
///         if groups.is_running(ship) {
///             fuel.0 -= 0.5 * tick.dt;
///         }
///     }
/// }
///
/// let app = App::new(Config::default()).add_fixed_system_with(
///     FixedStage::Gameplay,
///     "burn",
///     burn,
///     Access::new()
///         .writes::<Fuel>()
///         .reads::<Group>()
///         .reads::<Parent>()
///         .reads_resource::<Groups>(),
/// );
/// ```
pub struct EntityGroups<'w> {
    groups: Res<'w, Groups>,
    own: Read<'w, Group>,
    parents: Read<'w, Parent>,
}

impl fmt::Debug for EntityGroups<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EntityGroups")
            .field("groups", &*self.groups)
            .finish_non_exhaustive()
    }
}

impl<'w> EntityGroups<'w> {
    /// The groups of `world`'s entities, as they are now.
    ///
    /// # Panics
    ///
    /// If `world` is not an [`App`](crate::App)'s, or one of the three types
    /// it reads is borrowed mutably.
    pub fn new(world: &'w World) -> Self {
        Self {
            groups: world.resource::<Groups>(),
            own: world.read::<Group>(),
            parents: world.read::<Parent>(),
        }
    }

    /// The group `entity` is in: its own [`Group`], or else that of its
    /// nearest [`Parent`] that has one, or else [`Group::MAIN`].
    pub fn group(&self, entity: Entity) -> Group {
        let mut at = entity;
        for _ in 0..=MOST_PARENTS {
            if let Some(&group) = self.own.get(at) {
                return group;
            }
            let Some(parent) = self.parents.get(at) else {
                break;
            };
            at = parent.entity;
        }
        Group::MAIN
    }

    /// Whether the group `entity` is in runs.
    pub fn is_running(&self, entity: Entity) -> bool {
        self.groups.stopped.is_empty() || self.groups.is_running(self.group(entity))
    }

    /// Whether the group `entity` is in is drawn.
    pub fn is_shown(&self, entity: Entity) -> bool {
        self.groups.hidden.is_empty() || self.groups.is_shown(self.group(entity))
    }

    /// Whether a group is stopped: if none is, every entity runs.
    pub(crate) fn any_stopped(&self) -> bool {
        !self.groups.stopped.is_empty()
    }

    /// Which groups run and which are drawn.
    pub(crate) fn groups(&self) -> &Groups {
        &self.groups
    }
}

#[cfg(test)]
mod tests;
