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

//! A game's own modes in the main loop (roadmap M18.3, ADR-0143):
//! nadir-scene's [`Modes`], changed between ticks among the states
//! (`states.rs`); the play that they live in, which ends as the game leaves it
//! for a menu or a level, or as a save replaces its world; and what a change
//! of mode does to a fast-forward and to the sound.

use std::any::Any;

use nadir_ecs::World;
use nadir_scene::{
    FromValue, GameState, Mode, ModeSystems, Modes, SaveData, StateKind, StateMachine, Transition,
};

use crate::{PausedBuses, Saves, fast_forward, held_sound};

/// The modes' side of an [`App`](crate::App): the enter and exit systems of
/// the game's modes, if it has any
/// ([`App::add_mode`](crate::App::add_mode)). The world has the mode itself,
/// in [`Modes`].
pub(crate) struct GameModes(Option<Box<dyn AnyModes>>);

/// What becomes of a mode that the game asked for, and has not come to, as
/// it leaves a play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The next play starts in it.
    Kept,
    /// It is forgotten: the next play starts in the first mode.
    Dropped,
}

/// The enter and exit systems of the modes of one enum, whichever it is.
trait AnyModes {
    /// For [`GameModes::systems_mut`], which knows the enum.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// [`GameModes::step`].
    fn step(&self, world: &mut World, resumed: &mut PausedBuses) -> bool;

    /// Ends the play, if one is on. The next one is then a new one, not a
    /// save's, and starts in the mode that the game asked for, if it did and
    /// `asked` keeps that, or else in the first.
    fn end(&self, world: &mut World, asked: Asked);

    /// [`GameModes::in_play`].
    fn in_play(&self, world: &World) -> bool;

    /// Whether the next play goes on from a save.
    fn is_restored(&self, world: &World) -> bool;

    /// [`GameModes::mark_restored`].
    fn mark_restored(&self, world: &mut World, save: &SaveData);

    /// Takes the change queued out of [`Modes`], and returns what puts it
    /// back.
    fn set_aside(&self, world: &World) -> Box<dyn FnOnce(&World)>;

    /// [`GameModes::describe`].
    fn describe(&self) -> Vec<String>;
}

impl GameModes {
    /// None: a game that adds no modes of its own.
    pub(crate) fn none() -> Self {
        Self(None)
    }

    /// Adds the modes of `M`, `first` the one that each play starts in.
    ///
    /// # Panics
    ///
    /// If the game has modes already.
    pub(crate) fn add<M: Mode>(&mut self, first: M) {
        assert!(
            self.0.is_none(),
            "`App::add_mode` was called twice: a game has one enum of modes"
        );
        self.0 = Some(Box::new(ModeSystems::new(first)));
    }

    /// The enter and exit systems of the modes of `M`, to add to.
    ///
    /// # Panics
    ///
    /// If they are not the game's modes.
    pub(crate) fn systems_mut<M: Mode>(&mut self) -> &mut ModeSystems<M> {
        self.0
            .as_mut()
            .and_then(|modes| modes.as_any_mut().downcast_mut())
            .unwrap_or_else(|| {
                panic!(
                    "`{}` is not the enum of the game's modes: give it to `App::add_mode` first",
                    M::TYPE_NAME
                )
            })
    }

    /// Between ticks: starts a play in its mode, or makes the change queued, if
    /// either is due, and returns whether it did. `resumed` are the buses that
    /// have resumed since the last tick, to which it adds its own.
    pub(crate) fn step(&self, world: &mut World, resumed: &mut PausedBuses) -> bool {
        self.0
            .as_ref()
            .is_some_and(|modes| modes.step(world, resumed))
    }

    /// As the game makes `transition`, before the exit systems of the state
    /// it leaves: ends the play, if the transition leaves it, and settles the
    /// mode that the next one starts in.
    ///
    /// The play on a level starts in the mode that the game asked for along
    /// with the level, or since its last transition, as a menu may; otherwise
    /// in the first. So a mode asked for with a level whose loading the game
    /// leaves for another's is not that one's. A save's level has the mode
    /// that the save brings. And as the game goes back to its main menu, what
    /// it asked for is forgotten, so that the next game does not start in it.
    pub(crate) fn leave(&self, world: &mut World, transition: &Transition) {
        let Some(modes) = &self.0 else {
            return;
        };
        let asked = match &transition.to {
            GameState::InGame | GameState::Paused => return,
            GameState::Loading(_) if world.resource::<Saves>().waits_for(&transition.to) => {
                Asked::Dropped
            }
            GameState::Loading(_) => Asked::Kept,
            GameState::MainMenu | GameState::Boot => {
                // A mode chosen before the menu shows is the first game's. A
                // save restored before it does is the game that goes on.
                let from = transition.from.as_ref().map(GameState::kind);
                let back = !matches!(from, None | Some(StateKind::Boot | StateKind::MainMenu));
                if !back || modes.is_restored(world) {
                    return;
                }
                Asked::Dropped
            }
        };
        modes.end(world, asked);
    }

    /// Whether a play is on, in one of the game's modes.
    pub(crate) fn in_play(&self, world: &World) -> bool {
        self.0.as_ref().is_some_and(|modes| modes.in_play(world))
    }

    /// Ends the play that is on: a save is about to replace its world.
    pub(crate) fn end(&self, world: &mut World) {
        if let Some(modes) = &self.0 {
            modes.end(world, Asked::Dropped);
        }
    }

    /// Says that `save`, now restored, brought the world of the next play
    /// ([`Modes::mark_restored`]), and its mode, unless it is from before the
    /// game had modes: that play starts in the first.
    pub(crate) fn mark_restored(&self, world: &mut World, save: &SaveData) {
        if let Some(modes) = &self.0 {
            modes.mark_restored(world, save);
        }
    }

    /// Returns what `take` takes of the world for a save.
    ///
    /// A save asked for along with a level is of the level that the game
    /// leaves. So a mode asked for with them, which is that of the next
    /// level's play, is not in it.
    pub(crate) fn saving<T>(&self, world: &World, take: impl FnOnce(&World) -> T) -> T {
        let to_level = matches!(
            world.resource::<StateMachine>().queued(),
            Some(GameState::Loading(_))
        );
        let Some(modes) = self.0.as_ref().filter(|_| to_level) else {
            return take(world);
        };
        let put_back = modes.set_aside(world);
        let taken = take(world);
        put_back(world);
        taken
    }

    /// The modes' enter and exit systems, in the order they run, as the main
    /// loop logs them.
    pub(crate) fn describe(&self) -> Vec<String> {
        self.0.as_ref().map_or_else(Vec::new, |it| it.describe())
    }
}

impl<M: Mode> AnyModes for ModeSystems<M> {
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn step(&self, world: &mut World, resumed: &mut PausedBuses) -> bool {
        let change = self.apply_with(world, |world| {
            // Before the mode's systems, so that what they play is heard.
            fast_forward::end_running(world);
            *resumed = held_sound::before_mode(world, *resumed);
        });
        if change.is_some() {
            *resumed = held_sound::after_transition(world, *resumed);
        }
        change.is_some()
    }

    fn end(&self, world: &mut World, asked: Asked) {
        let next = ModeSystems::end(self, world);
        if let (Some(next), Asked::Kept) = (next, asked) {
            // Not with `set`: at the next transition, the game has not asked
            // for it again.
            *world.resource_mut::<Modes<M>>() = Modes::new(next);
        }
    }

    fn in_play(&self, world: &World) -> bool {
        world.resource::<Modes<M>>().in_play()
    }

    fn is_restored(&self, world: &World) -> bool {
        world.resource::<Modes<M>>().is_restored()
    }

    fn mark_restored(&self, world: &mut World, save: &SaveData) {
        let name = <Modes<M> as FromValue>::TYPE_NAME;
        if !save.globals.iter().any(|(global, _)| global == name) {
            ModeSystems::end(self, world);
        }
        world.resource_mut::<Modes<M>>().mark_restored();
    }

    fn set_aside(&self, world: &World) -> Box<dyn FnOnce(&World)> {
        let kept = *world.resource::<Modes<M>>();
        *world.resource_mut::<Modes<M>>() = Modes::new(kept.mode());
        Box::new(move |world| *world.resource_mut::<Modes<M>>() = kept)
    }

    fn describe(&self) -> Vec<String> {
        ModeSystems::describe(self)
            .map(|system| system.to_string())
            .collect()
    }
}

#[cfg(test)]
mod tests;
