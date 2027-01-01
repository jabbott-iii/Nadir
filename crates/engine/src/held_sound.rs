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

//! Sound that is held while the world stands still (roadmap M18.2,
//! ADR-0142): [`PausedBuses`], which a game sets, and the pausing and
//! resuming of those buses as the world stops and goes on.

use nadir_audio::{Audio, Bus};
use nadir_ecs::World;
use nadir_scene::{GameState, StateKind, StateMachine};

use crate::sound::{AudioState, STOP_MS, sent};
use crate::{FastForward, speed};

/// How long a bus takes to fall silent, and to rise again, in milliseconds:
/// long enough not to click.
const FADE_MS: u32 = 50;

/// The buses whose sound is held while the world stands still: a resource
/// that a game sets. It starts with the effects' and the ambience's, so the
/// music and the interface's sounds play on, as in most games.
///
/// The engine holds them:
///
/// - at a [`SimSpeed`](crate::SimSpeed) of 0;
/// - in [`GameState::Paused`];
/// - while a [`FastForward`] runs, whose ticks would play hundreds of sounds
///   at once;
/// - with the `dev` feature, while F5 has the game's time paused.
///
/// A bus that is held falls silent over 50 ms, and what plays on it keeps
/// its place ([`Audio::pause_bus`]). Once the world goes on, so does the
/// sound, from there.
///
/// - **What is played meanwhile:** a sound that does not loop is left out,
///   so that nothing bursts out afterward. So is that of an
///   [`AudioEmitter`](crate::AudioEmitter) that starts then and does not
///   loop. A sound that loops, and a track, wait with the rest.
/// - **When:** at the start of a frame, before its ticks, and as the game
///   goes from one state to another, or from one of its own modes to another
///   ([`Modes`](nadir_scene::Modes)), before the systems of the transition
///   run. So what the enter systems of [`GameState::InGame`] play as the game
///   goes on is heard, and what those of [`GameState::Paused`] play on a held
///   bus is not: play a menu's sounds on [`Bus::Ui`]. If the systems of a
///   transition stop the world again, as with a speed of 0, the sound stays
///   held.
/// - **A loop whose entity goes** while its bus is held, or with the systems
///   of the transition that ends the pause, is not heard again.
/// - **A world that is left** takes its sound with it. Once the game is in
///   [`GameState::MainMenu`], the level of a [`GameState::Loading`] has
///   replaced the last, or a save is loaded, what was held and does not loop
///   ends, so that it is not heard over what comes next. The enter systems
///   of the main menu run before that, so what they play once belongs on
///   [`Bus::Ui`] too.
/// - **A volume slider** of a held bus, in a pause menu, has nothing to be
///   judged by. The menu can play a sample on [`Bus::Ui`].
///
/// A game may pause other buses itself, with [`Audio::pause_bus`], as for a
/// dialog. A bus set here is the engine's, which resumes it as the world
/// goes on.
///
/// ```
/// use nadir::prelude::*;
///
/// // The music stops with the world too, and the wind blows on.
/// let app = App::new(Config::default()).insert_resource(PausedBuses {
///     music: true,
///     ambience: false,
///     ..PausedBuses::default()
/// });
/// # let _ = app;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PausedBuses {
    /// The music's: [`Bus::Music`].
    pub music: bool,
    /// The sound effects': [`Bus::Sfx`].
    pub sfx: bool,
    /// The interface's sounds': [`Bus::Ui`].
    pub ui: bool,
    /// The ambient loops': [`Bus::Ambience`].
    pub ambience: bool,
}

/// The effects' and the ambience's.
impl Default for PausedBuses {
    fn default() -> Self {
        Self {
            sfx: true,
            ambience: true,
            ..Self::NONE
        }
    }
}

impl PausedBuses {
    /// None of them: all sound plays on.
    pub const NONE: Self = Self {
        music: false,
        sfx: false,
        ui: false,
        ambience: false,
    };

    /// Whether it has `bus`.
    pub const fn get(&self, bus: Bus) -> bool {
        match bus {
            Bus::Music => self.music,
            Bus::Sfx => self.sfx,
            Bus::Ui => self.ui,
            Bus::Ambience => self.ambience,
        }
    }

    /// Adds `bus`, or takes it out.
    pub fn set(&mut self, bus: Bus, paused: bool) {
        let it = match bus {
            Bus::Music => &mut self.music,
            Bus::Sfx => &mut self.sfx,
            Bus::Ui => &mut self.ui,
            Bus::Ambience => &mut self.ambience,
        };
        *it = paused;
    }

    /// The buses that either has.
    fn or(self, other: Self) -> Self {
        Self {
            music: self.music || other.music,
            sfx: self.sfx || other.sfx,
            ui: self.ui || other.ui,
            ambience: self.ambience || other.ambience,
        }
    }
}

/// What the engine holds: its own resource.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HeldSound {
    /// The buses it paused and has not resumed, as far as the queue took
    /// it.
    held: PausedBuses,
    /// Those of them whose sounds that do not loop have still to end, as the
    /// queue was full: none of them resumes before.
    ending: PausedBuses,
    /// Whether F5 has the game's time paused, whatever its state.
    time_paused: bool,
}

impl HeldSound {
    /// Nothing held.
    pub(crate) fn new() -> Self {
        Self {
            held: PausedBuses::NONE,
            ending: PausedBuses::NONE,
            time_paused: false,
        }
    }

    /// Ends the sounds on `bus` that do not loop, if they have still to end.
    /// Returns whether none has.
    fn end(&mut self, bus: Bus, audio: &Audio) -> bool {
        if self.ending.get(bus) {
            let stop = |audio: &Audio| audio.stop_unlooped(bus, FADE_MS);
            self.ending.set(bus, sent(audio, stop).is_none());
        }
        !self.ending.get(bus)
    }
}

/// Before a frame's ticks: holds the sound if the world stands still in the
/// state the game is in, and lets it go on if not. `time_paused` says
/// whether F5 has the game's time paused.
pub(crate) fn follow(world: &World, time_paused: bool) {
    world.resource_mut::<HeldSound>().time_paused = time_paused;
    let kind = world.resource::<StateMachine>().state().kind();
    // The last level is there until the next has replaced it, and then
    // `leave` hears of it.
    if kind != StateKind::Loading {
        hold(world, stands_still(world, kind));
    }
}

/// Before the systems of the transition queued, if there is one: as the
/// state it leads to has it. The main menu and a loading leave the world,
/// so the sound stays as it is until [`leave`]. `resumed` are the buses that
/// resumed since the last tick, with the changes before this one. Returns
/// them with those that resume now, for [`after_transition`].
pub(crate) fn before_transition(world: &World, resumed: PausedBuses) -> PausedBuses {
    let next = world
        .resource::<StateMachine>()
        .queued()
        .map(GameState::kind);
    match next {
        Some(kind @ (StateKind::Boot | StateKind::InGame | StateKind::Paused)) => {
            resumed.or(hold(world, stands_still(world, kind)))
        }
        Some(StateKind::MainMenu | StateKind::Loading) | None => resumed,
    }
}

/// Before the systems of a change of mode, in the state the game is in: a
/// fast-forward that the change ended held the sound, and it goes on now.
/// `resumed` are as for [`before_transition`]. Returns them with those that
/// resume now, for [`after_transition`].
pub(crate) fn before_mode(world: &World, resumed: PausedBuses) -> PausedBuses {
    let kind = world.resource::<StateMachine>().state().kind();
    resumed.or(hold(world, stands_still(world, kind)))
}

/// After the systems of a transition or of a change of mode, which may have
/// taken emitters out of the world, or stopped it again: `resumed` are the
/// buses that resumed since the last tick. Returns them with those that
/// resume now, for the change that may follow.
pub(crate) fn after_transition(world: &World, resumed: PausedBuses) -> PausedBuses {
    stop_gone(world, resumed);
    let kind = world.resource::<StateMachine>().state().kind();
    match kind {
        StateKind::Boot | StateKind::InGame | StateKind::Paused => {
            return resumed.or(hold(world, stands_still(world, kind)));
        }
        StateKind::MainMenu => leave(world),
        // Until its level has replaced the last.
        StateKind::Loading => {}
    }
    resumed
}

/// Stops the loops whose emitters have gone from the world, on the buses
/// `resumed`, those that resumed since the last tick: at once, before a bus
/// has risen enough for them to be heard.
pub(crate) fn stop_gone(world: &World, resumed: PausedBuses) {
    if resumed != PausedBuses::NONE {
        let audio = world.resource::<Audio>();
        let mut state = world.resource_mut::<AudioState>();
        state.stop_gone(world, &audio, resumed, 0);
    }
}

/// Once the world whose sound may be held is left, for the main menu or
/// another level: ends what was held of it, and lets the sound go on.
pub(crate) fn leave(world: &World) {
    end_held(world);
    let time_paused = world.resource::<HeldSound>().time_paused;
    hold(world, time_paused);
}

/// Ends what is held and does not loop: at once, or before its bus resumes
/// if the queue is full.
pub(crate) fn end_held(world: &World) {
    let audio = world.resource::<Audio>();
    let sound = &mut *world.resource_mut::<HeldSound>();
    sound.ending = sound.held;
    for bus in Bus::ALL {
        sound.end(bus, &audio);
    }
}

/// Whether the world stands still in a state of `kind`, or a fast-forward
/// runs there.
fn stands_still(world: &World, kind: StateKind) -> bool {
    world.resource::<HeldSound>().time_paused
        || kind == StateKind::Paused
        || speed::in_state(world, kind) == 0.0
        || world.resource::<FastForward>().runs_in(kind)
}

/// Pauses the game's [`PausedBuses`] if `still`, and resumes those that are
/// paused if not. Returns the buses that resume.
fn hold(world: &World, still: bool) -> PausedBuses {
    let wanted = if still {
        *world.resource::<PausedBuses>()
    } else {
        PausedBuses::NONE
    };
    let mut resumed = PausedBuses::NONE;
    let sound = &mut *world.resource_mut::<HeldSound>();
    if sound.held == wanted {
        return resumed;
    }
    let audio = world.resource::<Audio>();
    // First, so that a loop whose emitter went while its bus was paused is
    // not heard again as the bus resumes.
    let mut state = world.resource_mut::<AudioState>();
    state.stop_gone(world, &audio, sound.held, STOP_MS);
    for bus in Bus::ALL {
        let pause = wanted.get(bus);
        if pause == sound.held.get(bus) {
            continue;
        }
        // One that a full queue dropped is sent again in the next frame.
        let taken = if pause {
            sent(&audio, |audio| audio.pause_bus(bus, FADE_MS)).is_some()
        } else {
            sound.end(bus, &audio) && sent(&audio, |audio| audio.resume_bus(bus, FADE_MS)).is_some()
        };
        if taken {
            sound.held.set(bus, pause);
            resumed.set(bus, !pause);
        }
    }
    resumed
}

#[cfg(test)]
mod tests;
