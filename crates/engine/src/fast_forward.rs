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

//! Fast-forward (roadmap M18.2, ADR-0142): [`FastForward`], many ticks run
//! as fast as the machine can, spread over frames within a budget of time.

use std::time::Duration;

use nadir_ecs::World;
use nadir_scene::{StateKind, StateMachine};

use crate::speed;

/// Many ticks run as fast as the machine can, behind a loading screen say:
/// the first months of a campaign, or a night slept through. A resource of
/// every [`App`](crate::App), which starts one with [`FastForward::start`]
/// and says how far it is.
///
/// Each frame of it runs ticks until its budget of time is spent, and at
/// least one, then the frame stages once, as ever. No other ticks come
/// meanwhile. Real time goes on in the frame after its last tick.
///
/// - **It begins** with the next frame in which the game plays: in
///   [`GameState::InGame`](nadir_scene::GameState::InGame), or
///   [`GameState::Boot`](nadir_scene::GameState::Boot) in a game without
///   states, at a [`SimSpeed`](crate::SimSpeed) above 0. Until then it
///   waits: in a menu, while a level loads, or at a speed of 0.
/// - **It ends** with its last tick, or where the game stops: at a speed of
///   0, or once the game leaves the state it began in, as for
///   [`GameState::Paused`](nadir_scene::GameState::Paused). It ends as one
///   of the game's own modes gives way to another too
///   ([`Modes`](nadir_scene::Modes)), so that a battle that comes up is the
///   player's to play. The ticks left are not made up later:
///   [`FastForward::ticks_run`] says how many ran, and the game can start
///   another for the rest. A save that is loaded ends it too, even one asked
///   for as the save's level comes into play, so that its game goes on from
///   where it was.
/// - **Its ticks** are as any others, so the world after them is the same as
///   after as many in real time with nothing pressed, whatever the budget.
///   What the player presses, types or turns meanwhile is in none of their
///   actions: one that was held reads as let go, without a tick in which it
///   is just released. A replay that plays
///   ([`App::play_replay`](crate::App::play_replay)) feeds them as it feeds
///   any.
/// - **What still reaches them:** a command that a frame system sends
///   ([`PlayerCommands`](crate::PlayerCommands)) is the next tick's, as
///   ever, so a loading screen sends none that would change the outcome.
///   And the live input itself can still be read: the pointer's place and
///   the device used last, from [`Input`](nadir_input::Input), and the
///   frame's events, from [`UiEvents`](nadir_input::UiEvents). Like any tick
///   that is to replay, its ticks must not go by them.
/// - **Its frames** draw the world as it goes by, so a game that wants it
///   hidden draws over it. Their [`Frame::dt`](nadir_core::time::Frame::dt)
///   is real time, and [`UiEvents`](nadir_input::UiEvents) has their events,
///   for a loading screen that can be canceled. A frame system reads the
///   events that all of its frame's ticks sent, which may be hundreds.
/// - **Its sound:** the [`PausedBuses`](crate::PausedBuses) are held, so the
///   effects of its ticks are not heard, and the music plays on. What its
///   ticks play on the other buses is heard, all of a frame's at once.
///
/// How many ticks a frame runs depends on the machine, and the player may
/// cancel it. So a tick may start one, but must decide nothing by how far it
/// is: it is not in a replay, a save or the world's hash.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::input::{UiEvent, UiEvents};
/// use nadir::TICK_HZ;
/// use nadir::prelude::*;
///
/// /// A new game starts a minute in, with its ships on their way.
/// fn new_game(world: &World, transition: &Transition) {
///     // Not each time the game goes on from its pause menu.
///     if transition.from != Some(GameState::Paused) {
///         let ticks = 60 * u64::from(TICK_HZ);
///         let budget = Duration::from_millis(12);
///         world.resource_mut::<FastForward>().start(ticks, budget);
///     }
/// }
///
/// /// How full the bar of the loading screen is.
/// struct Bar(f32);
///
/// fn loading_screen(world: &World, _: &Frame) {
///     let mut forward = world.resource_mut::<FastForward>();
///     if !forward.is_running() {
///         return;
///     }
///     // A game draws its screen here, over the world, with this bar.
///     world.resource_mut::<Bar>().0 = forward.progress();
///     // Escape skips the rest.
///     for event in world.resource::<UiEvents>().events() {
///         if matches!(event, UiEvent::Key { key: Key::Escape, pressed: true, .. }) {
///             forward.stop();
///         }
///     }
/// }
///
/// let mut app = App::new(Config::default())
///     .insert_resource(StateMachine::new(GameState::InGame))
///     .insert_resource(Bar(0.0))
///     .on_enter(StateKind::InGame, "new_game", new_game)
///     .add_frame_system(FrameStage::Ui, "loading_screen", loading_screen);
/// loop {
///     app.update(Duration::from_millis(16), &[]);
///     if !app.world().resource::<FastForward>().is_running() {
///         break;
///     }
/// }
/// assert_eq!(app.world().resource::<FastForward>().ticks_run(), 3_600);
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FastForward {
    ticks: u64,
    ticks_run: u64,
    budget: Duration,
    stage: Stage,
}

/// Where a fast-forward is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// None was asked for, or it has ended.
    #[default]
    Over,
    /// Asked for: it waits until the game plays.
    Waiting,
    /// Its ticks run, in the state of this kind.
    Running(StateKind),
}

impl FastForward {
    /// Asks for a fast-forward of `ticks` ticks, in place of any other,
    /// which spends `budget_per_frame` of each frame's time on them.
    ///
    /// The budget is checked after each tick, so a frame goes over it by
    /// part of a tick, and runs one tick if it is zero. For a screen that
    /// keeps moving, leave time to draw: at 60 frames a second, 12 ms of
    /// each frame's 16.7. A longer budget is done sooner, with fewer frames
    /// a second.
    ///
    /// A tick that calls it is the last of its frame, and the first of the
    /// fast-forward is the one after it.
    pub fn start(&mut self, ticks: u64, budget_per_frame: Duration) {
        *self = Self {
            ticks,
            ticks_run: 0,
            budget: budget_per_frame,
            stage: if ticks > 0 {
                Stage::Waiting
            } else {
                Stage::Over
            },
        };
    }

    /// Ends it where it is, as for a player who cancels it.
    pub fn stop(&mut self) {
        self.stage = Stage::Over;
    }

    /// Whether one was asked for and has not ended: from
    /// [`FastForward::start`], while it waits and while its ticks run.
    pub fn is_running(&self) -> bool {
        self.stage != Stage::Over
    }

    /// The ticks last asked for: 0 before the first
    /// [`FastForward::start`].
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// How many of them have run, the one whose systems run now included.
    /// It keeps the count once it has ended.
    pub fn ticks_run(&self) -> u64 {
        self.ticks_run
    }

    /// How far it is, from 0 to 1: the share of its ticks that have run. 1
    /// if it is of no ticks.
    pub fn progress(&self) -> f32 {
        if self.ticks == 0 {
            1.0
        } else {
            (self.ticks_run as f64 / self.ticks as f64) as f32
        }
    }

    /// Whether its ticks run in the state of `kind`, or would begin to if the
    /// game were there.
    pub(crate) fn runs_in(&self, kind: StateKind) -> bool {
        match self.stage {
            Stage::Over => false,
            Stage::Waiting => is_play(kind),
            Stage::Running(running) => running == kind,
        }
    }
}

/// Whether the game plays in the state of `kind`, unless it stands still at
/// a speed of 0: a fast-forward runs only there.
fn is_play(kind: StateKind) -> bool {
    match kind {
        StateKind::Boot | StateKind::InGame => true,
        StateKind::MainMenu | StateKind::Loading | StateKind::Paused => false,
    }
}

/// The state the game plays in, if it plays.
fn playing(world: &World) -> Option<StateKind> {
    let kind = world.resource::<StateMachine>().state().kind();
    (is_play(kind) && speed::in_state(world, kind) > 0.0).then_some(kind)
}

/// At a frame's start: begins the fast-forward that is due, and ends the one
/// whose game has stopped. Returns the budget of the one whose ticks the
/// frame runs.
pub(crate) fn start_frame(world: &World) -> Option<Duration> {
    if is_due(world)
        && let Some(kind) = playing(world)
    {
        world.resource_mut::<FastForward>().stage = Stage::Running(kind);
    }
    goes_on(world).then(|| world.resource::<FastForward>().budget)
}

/// Whether one was asked for that can begin with the next frame.
pub(crate) fn is_due(world: &World) -> bool {
    world.resource::<FastForward>().stage == Stage::Waiting && playing(world).is_some()
}

/// Counts the fast-forward's tick that is about to run.
pub(crate) fn count_tick(world: &World) {
    world.resource_mut::<FastForward>().ticks_run += 1;
}

/// Whether the next tick is the fast-forward's too. If its last has run, or
/// the game does not play in the state it began in, it ends.
pub(crate) fn goes_on(world: &World) -> bool {
    let playing = playing(world);
    let mut forward = world.resource_mut::<FastForward>();
    let Stage::Running(kind) = forward.stage else {
        return false;
    };
    if forward.ticks_run == forward.ticks || playing != Some(kind) {
        forward.stage = Stage::Over;
    }
    forward.is_running()
}

/// Ends the one whose ticks run, as the game goes to another of its modes.
/// One that waits to begin goes on.
pub(crate) fn end_running(world: &World) {
    let mut forward = world.resource_mut::<FastForward>();
    if let Stage::Running(_) = forward.stage {
        forward.stage = Stage::Over;
    }
}

#[cfg(test)]
mod tests;
