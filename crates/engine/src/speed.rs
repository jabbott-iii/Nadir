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

//! The game's speed (roadmap M18.1, ADR-0139): [`SimSpeed`], which a game
//! sets; [`MAX_TICKS_PER_FRAME`], the most ticks a frame runs at any speed;
//! and [`SimLag`], what a frame left out because it could not keep up. How
//! fast the time of one entity runs is a component of it,
//! [`TimeScale`](crate::TimeScale).

use std::time::Duration;

use nadir_core::time::{FixedClock, Frame};
use nadir_ecs::World;
use nadir_scene::{StateKind, StateMachine};

use crate::TICK_HZ;
use crate::app::MAX_FRAME;

/// The most ticks that one frame runs, whatever the [`SimSpeed`]. The ticks
/// due beyond them never run. A [`FastForward`](crate::FastForward) has a
/// budget of time in place of this, so its frames may run more.
///
/// Without a cap, a machine that is slow to run its ticks would take longer
/// over each frame than over the last, and owe more ticks in the next. With
/// it, the game falls behind instead, and [`SimLag`] says by how much.
///
/// It lets a game run at up to 32 times real time at 60 frames a second, and
/// at up to 16 times at 30.
pub const MAX_TICKS_PER_FRAME: u32 = 32;

/// How fast the game runs, as a factor of real time: a resource that a game
/// sets, for the speed buttons of a campaign map, or for a pause that leaves
/// the map on the screen. It starts at 1, real time. At 2, twice as many
/// ticks run in the same time, at 0.5 half as many, and at 0 none.
///
/// A tick is [`TICK_HZ`] to the second of the game's time at any speed, so
/// the simulation takes the same steps, only sooner or later. A new speed
/// holds from the next frame. A tick that sets it to 0 is the last to run,
/// though more were due in its frame, so a game that stops itself stops at
/// that tick.
///
/// - **What follows it:** the ticks, and what is drawn by the time they add
///   up to, `RenderFrame::time`: clips, animated tiles and particles.
/// - **What does not:** the frames, whose
///   [`Frame::dt`](nadir_core::time::Frame::dt) stays real time, so that a
///   camera or a UI that moves by it keeps its pace; sound, at any speed
///   above 0; and the ticks of
///   [`GameState::MainMenu`](nadir_scene::GameState::MainMenu) and
///   [`GameState::Paused`](nadir_scene::GameState::Paused), which run the
///   menus, and come in real time whatever the speed is.
/// - **Limits:** a frame runs at most [`MAX_TICKS_PER_FRAME`], and
///   [`SimLag`] tells of the time left out. A speed below 0, or one that is
///   not a number, counts as 0. An infinite one runs the most ticks in every
///   frame. To run many ticks behind a loading screen, start a
///   [`FastForward`](crate::FastForward), whose pace the speed does not
///   change.
/// - **At 0,** no tick runs to set the speed again or to open a pause menu,
///   so a frame system has to, from the frame's
///   [`UiEvents`](nadir_input::UiEvents), as below. The sound of the
///   [`PausedBuses`](crate::PausedBuses) is held: the effects and the
///   ambience, unless the game chooses others. All that a tick does waits
///   for the next one:
///   - What the player presses reaches the actions then, and how far the
///     wheel turns adds up until then.
///   - The [`PlayerCommands`](crate::PlayerCommands) sent are carried out
///     then, and the [`SaveEvent`](crate::SaveEvent) of a save or a load is
///     sent then at the earliest, though the save itself is made at once.
///   - What is spawned gets its colliders in
///     [`Collisions`](crate::Collisions) then. So to start a level stopped,
///     set 0 in its first tick, not before it.
/// - **Replays:** a replay holds what each tick read, so it plays the same at
///   any speed. The speed is not in it, nor in a save or the world's hash. So
///   a tick must decide nothing by a speed that a frame system set. A tick
///   that sets it to 0 stops the replay too, until something sets it again.
///
/// With the `dev` feature, F5 to F7 and the console's `timescale` pause and
/// scale the game's time on top of this, and never change it.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::input::{UiEvent, UiEvents};
/// use nadir::prelude::*;
/// use nadir::{Event, SimSpeed};
///
/// /// Space stops the game and runs it again; 1 to 3 set how fast it runs.
/// fn speed_keys(world: &World, _: &Frame) {
///     let mut speed = world.resource_mut::<SimSpeed>();
///     for event in world.resource::<UiEvents>().events() {
///         let UiEvent::Key { key, pressed: true, repeat: false } = *event else {
///             continue;
///         };
///         speed.0 = match key {
///             Key::Space if speed.0 > 0.0 => 0.0,
///             Key::Space | Key::Digit1 => 1.0,
///             Key::Digit2 => 2.0,
///             Key::Digit3 => 4.0,
///             _ => continue,
///         };
///     }
/// }
///
/// let mut app = App::new(Config::default())
///     .add_frame_system(FrameStage::Ui, "speed_keys", speed_keys);
/// let mut ticks_after = |key| {
///     // A frame that brings the key's press, then one a twentieth of a
///     // second long, which holds three ticks of real time.
///     app.update(Duration::ZERO, &[Event::Key { key, pressed: true, repeat: false }]);
///     app.update(Duration::from_millis(50), &[]);
///     app.world().resource::<TickStats>().ticks
/// };
/// assert_eq!(ticks_after(Key::Digit1), 3);
/// assert_eq!(ticks_after(Key::Digit3), 12);
/// assert_eq!(ticks_after(Key::Space), 0);
/// assert_eq!(ticks_after(Key::Space), 3);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SimSpeed(pub f32);

/// Real time.
impl Default for SimSpeed {
    fn default() -> Self {
        Self(1.0)
    }
}

/// How much of the game's time the frame left out, because the machine could
/// not keep up: a resource. Zero while it does.
///
/// The loop writes it with [`TickStats`](crate::TickStats), after the
/// frame's ticks, so frame systems read their own frame's. It is the time of
/// the ticks that were due and never run:
///
/// - those over [`MAX_TICKS_PER_FRAME`], at a high [`SimSpeed`] or a low
///   frame rate;
/// - those of a frame longer than 250 ms, which counts for 250 ms.
///
/// The frames of a [`FastForward`](crate::FastForward) leave out none.
///
/// A machine that runs the ticks more slowly than they come due at that speed
/// reaches one of the two in time: each frame takes longer than the last, and
/// so owes more ticks. But a single stall is one frame's lag too, so tell the
/// player only once a lag has lasted. A tick must not read it: it depends on
/// the machine, so a replay would go another way.
///
/// ```
/// use std::time::Duration;
///
/// use nadir::prelude::*;
/// use nadir::{SimLag, SimSpeed, TICK_HZ};
///
/// /// The speed that the last frame reached, for a HUD to show beside the
/// /// one the player chose.
/// fn reached(world: &World) -> f32 {
///     let ran = world.resource::<TickStats>().ticks as f32 / TICK_HZ as f32;
///     let left_out = world.resource::<SimLag>().0.as_secs_f32();
///     let due = ran + left_out;
///     let chosen = world.resource::<SimSpeed>().0;
///     if due > 0.0 { chosen * ran / due } else { chosen }
/// }
///
/// // A tenth of a second at 10 times real time: 60 ticks are due.
/// let mut app = App::new(Config::default()).insert_resource(SimSpeed(10.0));
/// app.update(Duration::from_millis(100), &[]);
/// assert_eq!(app.world().resource::<TickStats>().ticks, 32);
/// // The time of the other 28 was left out, so the game ran at 5.3 times.
/// assert_eq!(app.world().resource::<SimLag>().0.as_millis(), 466);
/// assert!((reached(app.world()) - 5.333).abs() < 0.001);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SimLag(pub Duration);

/// The speed that `world`'s ticks run at, 0 or more: the game's
/// [`SimSpeed`] while it plays, and real time in the menus, whose ticks move
/// no one.
pub(crate) fn of(world: &World) -> f32 {
    in_state(world, world.resource::<StateMachine>().state().kind())
}

/// The speed they run at in a state of `kind`: see [`of`].
pub(crate) fn in_state(world: &World, kind: StateKind) -> f32 {
    match kind {
        // `max` gives 0 for a speed that is not a number too.
        StateKind::Boot | StateKind::InGame => world.resource::<SimSpeed>().0.max(0.0),
        // No tick runs while loading.
        StateKind::MainMenu | StateKind::Paused | StateKind::Loading => 1.0,
    }
}

/// Starts a frame that comes `elapsed` after the last on `clock`, whose
/// longest frame is [`MAX_FRAME`], at a `speed` of 0 or more: makes the ticks
/// of it due, [`MAX_TICKS_PER_FRAME`] at most, and says what it left out.
pub(crate) fn begin_frame(
    clock: &mut FixedClock,
    elapsed: Duration,
    speed: f32,
) -> (Frame, SimLag) {
    let frame = clock.begin_frame_at(elapsed, speed);
    if speed == 0.0 {
        // Not one tick, though some may be left from the frame that began a
        // loading.
        clock.cap_ticks(0);
        return (frame, SimLag::default());
    }
    let dropped = u128::from(clock.cap_ticks(MAX_TICKS_PER_FRAME));
    let nanos = dropped * 1_000_000_000 / u128::from(TICK_HZ);
    let over = Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
    let clamped = scaled(elapsed.saturating_sub(MAX_FRAME), speed);
    (frame, SimLag(clamped.saturating_add(over)))
}

/// `time` at `factor` times its pace: none at a factor of 0 or less, or one
/// that is not a number, and at most what a [`Duration`] holds.
pub(crate) fn scaled(time: Duration, factor: f32) -> Duration {
    if factor == 1.0 {
        return time;
    }
    let seconds = time.as_secs_f64() * f64::from(factor);
    if seconds > 0.0 {
        Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX)
    } else {
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests;
