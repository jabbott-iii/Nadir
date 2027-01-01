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

//! A game's own modes (`docs/subsystems/scene.md`, "Modes"; ADR-0143): the
//! ways a game plays, such as a campaign map and a battle, as a second state
//! machine inside [`StateKind::InGame`], over an enum of the game's own
//! ([`Mode`]). The [`Modes`] resource holds the mode and the change queued,
//! and [`ModeSystems`] the systems that run on entering and on leaving a
//! mode.
//!
//! As with the states, nothing changes by itself: whoever runs the schedule
//! calls [`ModeSystems::apply`] between ticks, after the state's transition,
//! as the facade's `App` does. So a change queued in a tick is made after
//! that tick, and the rest of the tick sees the mode it started in.

use std::fmt;

use nadir_codec::json::Value;
use nadir_core::log::{debug, info};
use nadir_ecs::{RunCondition, World, run_system};

use crate::{
    FieldInfo, FromValue, GameState, Reflect, ReflectContext, ReflectEnum, ReflectError,
    ReflectErrorKind, ReflectKind, StateKind, StateMachine,
};

/// The most modes a game's enum may have.
pub const MAX_MODES: usize = 32;

/// A game's own enum of the ways it plays, such as a campaign map and a
/// battle. While it plays, the game is in one of them at a time ([`Modes`]).
///
/// [`reflect_enum!`](crate::reflect_enum) defines the enum, so that saves can
/// keep the mode. It has at most [`MAX_MODES`] variants, and needs these
/// derives:
///
/// ```
/// use nadir_scene::Mode;
///
/// nadir_scene::reflect_enum! {
///     /// What the player is doing.
///     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
///     pub enum Scene { Map, Battle }
/// }
///
/// impl Mode for Scene {}
/// ```
pub trait Mode: ReflectEnum + Copy + Eq + fmt::Debug + Send + Sync {}

/// The mode a game is in and the change queued: a world resource, for the
/// game's enum `M`.
///
/// The game is in a mode while a **play** is on: in [`StateKind::InGame`], or
/// in [`StateKind::Paused`], which is a part of it. A play starts as the game
/// comes to one of these from its main menu, from the loading of a level, or
/// as the program starts. It ends as the game goes back to a menu or a
/// loading. Where an enter system of the state asks to leave it at once, no
/// play starts.
///
/// Systems ask for the mode ([`Modes::mode`], [`Modes::is`]), and for another
/// one with [`Modes::set`]:
///
/// - While a play is on, the change is queued. [`ModeSystems::apply`] makes
///   it between ticks: it runs the exit systems of the mode left, then the
///   enter systems of the new one.
/// - While none is, no mode's systems run, and `set` chooses at once the mode
///   that the next play starts in. Without it, each play starts in the first
///   mode, which [`ModeSystems::new`] was given.
/// - Asked for along with a state that leaves the play, such as the loading of
///   another level, the change waits for that transition, and is never made in
///   the play that it ends. [`ModeSystems::end`] gives it back, for the play
///   that comes next.
///
/// Registered as a saved resource
/// ([`TypeRegistry::register_saved_resource`](crate::TypeRegistry::register_saved_resource)),
/// it is in each save, under the enum's name, with the change that is queued.
/// So a game saved in the tick that asked for a battle goes on into that
/// battle once it is loaded.
///
/// ```
/// use nadir_scene::{Mode, Modes};
/// # nadir_scene::reflect_enum! {
/// #     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// #     pub enum Scene { Map, Battle }
/// # }
/// # impl Mode for Scene {}
///
/// let mut modes = Modes::new(Scene::Map);
/// // No play is on yet, so the next one starts in a battle.
/// modes.set(Scene::Battle);
/// assert!(modes.is(Scene::Battle));
/// assert!(!modes.in_play());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes<M> {
    mode: M,
    queued: Option<M>,
    play: Play,
}

/// Whether a play is on, and, while none is, what the next one goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Play {
    /// None is, and the game has not asked for the mode of the next one.
    Off,
    /// None is, and the game has asked for the mode of the next one.
    Asked,
    /// None is, and the world of the next one comes from a save.
    Restored,
    /// One is: the enter systems of its mode have run, or run now.
    On,
}

/// The functions `$condition::<$mode, AT>`, for every place `AT` that a mode
/// may have in its enum. A [`RunCondition`] is a plain function, which can't
/// hold a mode, so each place has a function of its own.
macro_rules! by_place {
    ($condition:ident, $mode:ty) => {
        by_place!($condition, $mode,
            0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15
            16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31)
    };
    ($condition:ident, $mode:ty, $($at:literal)*) => {
        [$($condition::<$mode, $at>),*]
    };
}

impl<M: Mode> Modes<M> {
    /// No play is on, and the next one starts in `first`. That does not count
    /// as a mode that the game asked for, as with [`Modes::set`], so
    /// [`ModeSystems::end`] does not give it back.
    pub fn new(first: M) -> Self {
        Self {
            mode: first,
            queued: None,
            play: Play::Off,
        }
    }

    /// The mode the game is in, or, while no play is on, the one that the
    /// next starts in.
    pub fn mode(&self) -> M {
        self.mode
    }

    /// Whether [`Modes::mode`] is `mode`.
    pub fn is(&self, mode: M) -> bool {
        self.mode == mode
    }

    /// The change queued, if any: the mode it goes to.
    pub fn queued(&self) -> Option<M> {
        self.queued
    }

    /// Whether a play is on, paused or not: from the enter systems of the
    /// mode it starts in to the exit systems of the one it ends in.
    pub fn in_play(&self) -> bool {
        self.play == Play::On
    }

    /// Whether the next play goes on from a save
    /// ([`Modes::mark_restored`]): no longer once it has started.
    pub fn is_restored(&self) -> bool {
        self.play == Play::Restored
    }

    /// Asks for the mode `next`. While a play is on, this queues the change,
    /// which [`ModeSystems::apply`] makes between ticks, and replaces one
    /// queued before. Once applied, a change to the mode the game is in does
    /// nothing.
    ///
    /// While no play is on, the next one starts in `next`, as a new one: not
    /// as one that goes on from a save, even if a save was restored before
    /// ([`Modes::mark_restored`]).
    pub fn set(&mut self, next: M) {
        if !self.in_play() {
            *self = Self {
                play: Play::Asked,
                ..Self::new(next)
            };
        } else if let Some(earlier) = self.queued.replace(next) {
            debug!("the change to the mode {earlier:?} gives way to a later one");
        }
    }

    /// Says that the world of the next play comes from a save, whether or not
    /// the save kept a mode, so that the enter systems of the mode it starts
    /// in hear of it ([`ModeChange::restored`]). The facade calls it once it
    /// has restored a save. While a play is on, it does nothing.
    ///
    /// A game that then starts anew, and does not go on from the save, asks
    /// for a mode ([`Modes::set`]). One that chooses the mode of the save's
    /// world itself, as for a save from before it had modes, calls this again
    /// after it has.
    pub fn mark_restored(&mut self) {
        if !self.in_play() {
            self.play = Play::Restored;
        }
    }

    /// A run condition for the tick systems of `mode`: it holds while the
    /// game is in the mode and in [`StateKind::InGame`], so a pause stops
    /// them. It asks for the mode the game is in, not the one queued.
    ///
    /// Asked in a world with no `Modes<M>` or no [`StateMachine`], it panics,
    /// naming the resource and the system.
    ///
    /// # Panics
    ///
    /// If `M` has more than [`MAX_MODES`] variants.
    pub fn tick_condition(mode: M) -> RunCondition {
        let conditions: [RunCondition; MAX_MODES] = by_place!(plays_in, M);
        conditions[place(mode)]
    }

    /// A run condition for the frame systems of `mode`: it holds while the
    /// game is in the mode, paused or not, so that what they draw stays
    /// behind a pause menu. It asks for the mode the game is in, not the one
    /// queued.
    ///
    /// Asked in a world with no `Modes<M>`, it panics, naming the resource
    /// and the system.
    ///
    /// # Panics
    ///
    /// If `M` has more than [`MAX_MODES`] variants.
    pub fn frame_condition(mode: M) -> RunCondition {
        let conditions: [RunCondition; MAX_MODES] = by_place!(is_in, M);
        conditions[place(mode)]
    }
}

/// Whether the game is in the mode at `AT` in its enum, paused or not.
fn is_in<M: Mode, const AT: usize>(world: &World) -> bool {
    let modes = world.resource::<Modes<M>>();
    modes.in_play() && M::ALL.get(AT) == Some(&modes.mode)
}

/// Whether the game plays in the mode at `AT` in its enum: not while paused.
fn plays_in<M: Mode, const AT: usize>(world: &World) -> bool {
    world.resource::<StateMachine>().is(StateKind::InGame) && is_in::<M, AT>(world)
}

/// The place of `mode` in its enum.
fn place<M: Mode>(mode: M) -> usize {
    check_count::<M>();
    M::ALL
        .iter()
        .position(|&other| other == mode)
        .expect("`ReflectEnum::ALL` has every variant of its enum")
}

/// Panics if the enum has more modes than there are run conditions for.
fn check_count<M: Mode>() {
    assert!(
        M::ALL.len() <= MAX_MODES,
        "`{}` has {} modes: a game has at most {MAX_MODES}",
        M::TYPE_NAME,
        M::ALL.len()
    );
}

/// A value of its own, as saves keep it: `{"mode": "Battle", "queued": null}`.
impl<M: Mode> Reflect for Modes<M> {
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
        let mode = cx.field("mode", |cx| self.mode.to_value(cx));
        let queued = cx.field("queued", |cx| self.queued.to_value(cx));
        Value::Object(vec![
            ("mode".to_string(), mode),
            ("queued".to_string(), queued),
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

/// With no play on, as a save is read before the play that goes on from it
/// starts.
impl<M: Mode> FromValue for Modes<M> {
    const TYPE_NAME: &'static str = M::TYPE_NAME;

    fn from_value(value: &Value, cx: &mut ReflectContext<'_>) -> Result<Self, ReflectError> {
        let Some(members) = value.as_object() else {
            return Err(cx.expected("an object", value));
        };
        let (mut mode, mut queued) = (None, None);
        for (name, member) in members {
            match name.as_str() {
                "mode" => mode = Some(cx.field("mode", |cx| M::from_value(member, cx))?),
                "queued" => queued = cx.field("queued", |cx| Option::from_value(member, cx))?,
                _ => cx.unknown_field(Self::TYPE_NAME, name),
            }
        }
        let Some(mode) = mode else {
            return Err(cx.error(ReflectErrorKind::MissingField { field: "mode" }));
        };
        Ok(Self {
            queued,
            ..Self::new(mode)
        })
    }
}

/// A change of mode, as its exit and enter systems are given it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ModeChange<M> {
    /// The mode left; `None` as a play starts.
    pub from: Option<M>,
    /// The mode entered; `None` as the play ends.
    pub to: Option<M>,
    /// Whether the play that starts goes on from a save, which brought its
    /// world ([`Modes::mark_restored`]). An enter system that spawns what a
    /// new battle has leaves it out then, since the save has it.
    pub restored: bool,
}

/// An enter or exit system of a mode: runs once when the mode is entered or
/// left, between ticks, with the change. It borrows from the world as any
/// system does, and its commands apply once the others of its change and its
/// kind (exit or enter) have run.
pub type ModeSystem<M> = fn(&World, &ModeChange<M>);

/// A named system of a mode.
#[derive(Clone, Copy, Debug)]
struct Hook<M> {
    mode: M,
    name: &'static str,
    run: ModeSystem<M>,
}

/// The enter and exit systems of each mode, and what starts a play in its
/// mode, changes the mode, and ends the play.
///
/// ```
/// use nadir_ecs::World;
/// use nadir_scene::{GameState, Mode, ModeSystems, Modes, StateMachine, StateSystems};
/// # nadir_scene::reflect_enum! {
/// #     #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// #     pub enum Scene { Map, Battle }
/// # }
/// # impl Mode for Scene {}
///
/// struct Log(Vec<&'static str>);
///
/// let mut world = World::new();
/// world.insert_resource(StateMachine::new(GameState::InGame));
/// world.insert_resource(Modes::new(Scene::Map));
/// world.insert_resource(Log(Vec::new()));
/// let states = StateSystems::new();
/// let mut modes = ModeSystems::new(Scene::Map);
/// modes
///     .on_enter(Scene::Map, "show_map", |world, _| {
///         world.resource_mut::<Log>().0.push("show the map");
///     })
///     .on_exit(Scene::Map, "hide_map", |world, _| {
///         world.resource_mut::<Log>().0.push("hide the map");
///     })
///     .on_enter(Scene::Battle, "spawn_ships", |world, _| {
///         world.resource_mut::<Log>().0.push("spawn the ships");
///     });
///
/// // Between two ticks: the state's transition, then the mode's.
/// states.apply(&mut world);
/// modes.apply(&mut world); // a play starts, on the map
/// world.resource_mut::<Modes<Scene>>().set(Scene::Battle);
/// modes.apply(&mut world);
/// assert!(world.resource::<Modes<Scene>>().is(Scene::Battle));
/// assert_eq!(
///     world.resource::<Log>().0,
///     ["show the map", "hide the map", "spawn the ships"],
/// );
/// ```
#[derive(Clone, Debug)]
pub struct ModeSystems<M> {
    first: M,
    enter: Vec<Hook<M>>,
    exit: Vec<Hook<M>>,
}

impl<M: Mode> ModeSystems<M> {
    /// No enter or exit systems, for a game whose plays start in `first`,
    /// unless it chooses another mode for one ([`Modes::set`]).
    ///
    /// # Panics
    ///
    /// If `M` has more than [`MAX_MODES`] variants.
    pub fn new(first: M) -> Self {
        check_count::<M>();
        Self {
            first,
            enter: Vec::new(),
            exit: Vec::new(),
        }
    }

    /// Adds a system to run each time `mode` is entered, after the mode's
    /// others.
    pub fn on_enter(&mut self, mode: M, name: &'static str, system: ModeSystem<M>) -> &mut Self {
        let run = system;
        self.enter.push(Hook { mode, name, run });
        self
    }

    /// Adds a system to run each time `mode` is left, after the mode's
    /// others.
    pub fn on_exit(&mut self, mode: M, name: &'static str, system: ModeSystem<M>) -> &mut Self {
        let run = system;
        self.exit.push(Hook { mode, name, run });
        self
    }

    /// Makes the mode's next step, if one is due, and returns it. Call it
    /// between ticks, after the state's transition
    /// ([`StateSystems::apply`](crate::StateSystems::apply)), never inside a
    /// tick.
    ///
    /// One is due only while the game's state has a play
    /// ([`StateKind::in_play`]), and no transition is queued that leaves it.
    /// That one comes first, and [`ModeSystems::end`] gives back the mode
    /// asked for meanwhile. Else a game that asks for a level and its mode as
    /// it enters a mode would come to the mode in the level that it leaves.
    ///
    /// - If no play is on, one starts: the enter systems of its mode run,
    ///   from `None`, then their commands apply. A change that is queued
    ///   waits for the next call.
    /// - Otherwise, the change queued is made. One to the mode the game is in
    ///   is dropped, at debug level, and returns `None`. Else the exit
    ///   systems of the mode left run, in the order they were added, while
    ///   the game is still in it, then their commands apply; the game goes to
    ///   the new mode; and its enter systems run, then their commands apply.
    ///
    /// The step is logged. A change that these systems queue waits for the
    /// next call: for the same tick in every replay, call this until it
    /// returns `None`, as the facade does, so that no tick runs in between,
    /// and stop after some calls, as two modes can ask for each other for
    /// ever. Each system runs as a schedule's does, named for borrow panics
    /// and timed for the profiler ([`run_system`]).
    ///
    /// # Panics
    ///
    /// If the world has no `Modes<M>` or no [`StateMachine`], or one of them
    /// is borrowed elsewhere.
    pub fn apply(&self, world: &mut World) -> Option<ModeChange<M>> {
        self.apply_with(world, |_| {})
    }

    /// Makes the mode's next step, if one is due, as [`ModeSystems::apply`]
    /// does, and calls `before` first: once the step is sure to be made, and
    /// before its systems run. The facade ends its fast-forward there.
    ///
    /// # Panics
    ///
    /// As [`ModeSystems::apply`].
    pub fn apply_with(
        &self,
        world: &mut World,
        before: impl FnOnce(&mut World),
    ) -> Option<ModeChange<M>> {
        let (from, to, restored) = next_step::<M>(world)?;
        let change = ModeChange {
            from,
            to: Some(to),
            restored,
        };
        before(world);
        if let Some(from) = from {
            run(world, &self.exit, from, &change);
            world.resource_mut::<Modes<M>>().mode = to;
            info!("the game goes from the mode {from:?} to {to:?}");
        } else {
            let whence = if restored { " from its save" } else { "" };
            info!("a play starts{whence}, in the mode {to:?}");
        }
        run(world, &self.enter, to, &change);
        Some(change)
    }

    /// Ends the play, if one is on: the exit systems of its mode run, to
    /// `None`, then their commands apply. Whether one was on or not, the next
    /// play then starts in the first mode, as a new one.
    ///
    /// Returns the mode that the game asked for ([`Modes::set`]) and has not
    /// come to, if any: the change queued in the play that ends, or, if none
    /// was on, the mode chosen for the next. To have the next play start in
    /// it, a caller puts [`Modes::new`] of it into the world, as the facade
    /// does where the game leaves for a level.
    ///
    /// Call it for a transition that leaves the play ([`StateKind::in_play`])
    /// before the exit systems of its state run
    /// ([`StateSystems::apply_with`](crate::StateSystems::apply_with)), and
    /// before a save replaces the world of a play.
    ///
    /// # Panics
    ///
    /// If the world has no `Modes<M>`, or it is borrowed elsewhere.
    pub fn end(&self, world: &mut World) -> Option<M> {
        let modes = *world.resource::<Modes<M>>();
        if modes.in_play() {
            let change = ModeChange {
                from: Some(modes.mode),
                to: None,
                restored: false,
            };
            run(world, &self.exit, modes.mode, &change);
            info!("the play ends, in the mode {:?}", modes.mode);
        }
        let mut modes = world.resource_mut::<Modes<M>>();
        let asked = match modes.play {
            Play::On => modes.queued,
            Play::Asked => Some(modes.mode),
            Play::Off | Play::Restored => None,
        };
        *modes = Modes::new(self.first);
        asked
    }

    /// Every enter and exit system, by mode in the order of the enum: each
    /// mode's exit systems, then its enter systems, each in the order they
    /// were added, which is the order they run in.
    pub fn describe(&self) -> impl Iterator<Item = ModeSystemInfo<M>> + '_ {
        M::ALL.iter().flat_map(|&mode| {
            let info = move |enter: bool| {
                move |hook: &Hook<M>| ModeSystemInfo {
                    mode,
                    enter,
                    name: hook.name,
                }
            };
            let exits = of(&self.exit, mode).map(info(false));
            exits.chain(of(&self.enter, mode).map(info(true)))
        })
    }
}

/// Takes the step that is due, if one is: the mode left, if a play is on;
/// the mode entered; and whether the play that starts goes on from a save.
fn next_step<M: Mode>(world: &World) -> Option<(Option<M>, M, bool)> {
    let state = world.resource::<StateMachine>();
    let leaves = |state: &GameState| !state.kind().in_play();
    if leaves(state.state()) || state.queued().is_some_and(leaves) {
        return None;
    }
    let modes = &mut *world.resource_mut::<Modes<M>>();
    if !modes.in_play() {
        let restored = modes.play == Play::Restored;
        modes.play = Play::On;
        return Some((None, modes.mode, restored));
    }
    let next = modes.queued.take()?;
    if next == modes.mode {
        debug!("the game is in the mode {next:?} already: no change");
        return None;
    }
    Some((Some(modes.mode), next, false))
}

/// The systems of `hooks` for `mode`.
fn of<M: Mode>(hooks: &[Hook<M>], mode: M) -> impl Iterator<Item = &Hook<M>> {
    hooks.iter().filter(move |hook| hook.mode == mode)
}

/// Runs the systems of `hooks` for `mode`, with `change`, then applies their
/// commands.
fn run<M: Mode>(world: &mut World, hooks: &[Hook<M>], mode: M, change: &ModeChange<M>) {
    for hook in of(hooks, mode) {
        run_system(world, hook.name, hook.run, change);
    }
    world.apply_commands();
}

/// One enter or exit system of a mode, as [`ModeSystems::describe`] lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeSystemInfo<M> {
    /// The mode it is for.
    pub mode: M,
    /// Whether it runs on entering the mode, rather than on leaving it.
    pub enter: bool,
    /// Its name.
    pub name: &'static str,
}

impl<M: fmt::Debug> fmt::Display for ModeSystemInfo<M> {
    /// As `exit  Map: hide_map` or `enter Battle: spawn_ships`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let when = if self.enter { "enter" } else { "exit " };
        write!(f, "{when} {:?}: {}", self.mode, self.name)
    }
}
