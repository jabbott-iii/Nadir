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

//! Replays: the game's actions played from a recording in place of the live
//! input ([`App::play_replay`](crate::App::play_replay)), and [`Replay`], how
//! far one got.

use nadir_ecs::World;
use nadir_input::{ActionSet, ActionState, Input, InputError, InputPlayer, ReplayErrorKind};
use nadir_scene::TypeRegistry;

use crate::app::LatchFn;
use crate::player_commands::CommandHooks;

/// A hash of every reflected component of `world`, as
/// [`TypeRegistry::hash_world`] takes it, with the context the engine gives
/// it. Determinism tests compare it run against run, tick after tick.
///
/// It is the same after the same ticks of the same replay, from the same
/// start, whatever the frames were, as long as:
///
/// - the game's frame systems change no reflected component, spawn or despawn
///   nothing, stop and start no group, and ask for no level of one
///   ([`Groups`](crate::Groups)), no state
///   ([`StateMachine`](nadir_scene::StateMachine)), no mode
///   ([`Modes`](nadir_scene::Modes)), no load
///   ([`Saves::load`](crate::Saves::load)) and no save that is loaded later;
/// - the systems that run as a state or a mode is entered or left, which may
///   ask for any of these, don't ask for each other's in a circle, which the
///   engine cuts off after 32 ([`App::update`](crate::App::update));
/// - no tick system reads what frames set (an [`Animator`](crate::Animator)'s
///   time, the `Sprite` fields that `nadir::animate` writes,
///   [`TickStats`](crate::TickStats)), whether an asset has loaded, or the
///   pointer or the wheel (ADR-0025);
/// - and none goes by the tick in which a save's
///   [`SaveEvent`](crate::SaveEvent) comes, which depends on the disk
///   (ADR-0141).
///
/// Resources are not in it, such as the mode the game is in and which groups
/// are stopped: a test of a game with modes or groups compares those too.
///
/// # Panics
///
/// If the world has no [`TypeRegistry`] (every [`App`](crate::App)'s has
/// one), or a reflected type's components, the registry, or the
/// [`AssetServer`](nadir_assets::AssetServer), [`Clips`](crate::Clips) or
/// [`CollisionLayers`](crate::CollisionLayers) resource are borrowed
/// mutably elsewhere, as [`reflect_context`](crate::reflect_context)
/// borrows them.
pub fn world_hash(world: &World) -> u64 {
    let registry = world.resource::<TypeRegistry>();
    crate::reflect_context(world, "nadir::world_hash", |cx| {
        registry.hash_world(world, &mut cx.hashing())
    })
}

/// How the replay that [`App::play_replay`](crate::App::play_replay) plays
/// is going: a resource that it adds.
///
/// `ticks` counts the replay's ticks that fed the actions so far. While a
/// tick's systems run, it counts that tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replay {
    /// Its ticks feed the actions.
    Playing {
        /// The ticks played, this one included.
        ticks: u64,
    },
    /// It ended with its last tick, the `ticks`-th. The ticks after it are
    /// latched from the live input.
    Ended {
        /// The ticks it held.
        ticks: u64,
    },
    /// After `ticks` ticks, the next could not be read. The ticks after
    /// the last played are latched from the live input.
    Failed {
        /// The ticks played before the one that could not be read.
        ticks: u64,
        /// Why it could not be read.
        error: InputError,
    },
}

/// A replay that is playing, whatever its action set.
pub(crate) trait PlayReplay {
    /// Starts a tick: latches the live input into a set of its own, so that
    /// [`Input`] keeps its ticks and nothing of it reaches the actions, and
    /// puts the replay's next tick into the game's [`ActionState`]. Returns
    /// the ticks played, this one included.
    fn latch(&mut self, input: &mut Input, world: &World) -> u64;

    /// The ticks played so far.
    fn ticks(&self) -> u64;

    /// What reading ahead found after the tick just latched: `Ok(true)` if
    /// another tick follows, `Ok(false)` at the end, or why the next tick
    /// cannot be read.
    fn ahead(&self) -> &Result<bool, InputError>;
}

/// A replay of the action set `A`, one tick read ahead of the actions, so
/// that its end is known as its last tick ends.
pub(crate) struct ReplayInput<A: ActionSet> {
    player: InputPlayer<'static, A>,
    /// The next tick's state.
    next: ActionState<A>,
    ahead: Result<bool, InputError>,
    ticks: u64,
    /// The live input's latch, into a set of its own.
    live: LatchFn,
    /// The game's player commands, which the next tick's are read into.
    commands: Option<CommandHooks>,
}

impl<A: ActionSet> ReplayInput<A> {
    /// Reads `player`'s first tick ahead, its commands into `world`'s
    /// player commands. `live` latches the live input into a set of its
    /// own.
    pub(crate) fn new(
        mut player: InputPlayer<'static, A>,
        live: LatchFn,
        commands: Option<CommandHooks>,
        world: &World,
    ) -> Self {
        let mut next = ActionState::new();
        let ahead = read_ahead(&mut player, &mut next, commands, world);
        Self {
            player,
            next,
            ahead,
            ticks: 0,
            live,
            commands,
        }
    }
}

/// Reads `player`'s next tick: its actions into `next`, and its commands
/// into the game's player commands, read ahead. `Ok(false)` at the end.
fn read_ahead<A: ActionSet>(
    player: &mut InputPlayer<'static, A>,
    next: &mut ActionState<A>,
    commands: Option<CommandHooks>,
    world: &World,
) -> Result<bool, InputError> {
    let Some(bytes) = player.next_tick_with_commands(next)? else {
        return Ok(false);
    };
    let read = match commands {
        Some(commands) => (commands.read_next)(world, bytes),
        // A game with no commands reads a tick of none.
        None if bytes.is_empty() => Ok(()),
        None => Err(0),
    };
    // The tick's commands end where the next tick starts.
    let start = player.position() - bytes.len();
    read.map_err(|at| InputError::Replay {
        offset: start + at,
        kind: ReplayErrorKind::UnreadableCommands,
    })?;
    Ok(true)
}

impl<A: ActionSet> PlayReplay for ReplayInput<A> {
    fn latch(&mut self, input: &mut Input, world: &World) -> u64 {
        (self.live)(input, world);
        // `next_tick` fills every action, so the state swapped out is
        // overwritten whole.
        std::mem::swap(&mut *world.resource_mut::<ActionState<A>>(), &mut self.next);
        if let Some(commands) = self.commands {
            (commands.take_next)(world);
        }
        self.ticks += 1;
        self.ahead = read_ahead(&mut self.player, &mut self.next, self.commands, world);
        self.ticks
    }

    fn ticks(&self) -> u64 {
        self.ticks
    }

    fn ahead(&self) -> &Result<bool, InputError> {
        &self.ahead
    }
}
