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

//! Player commands: the changes to the game that the player asks for
//! through a UI or the pointer, which the game's actions do not hold, sent
//! through [`PlayerCommands`] and kept in replays (roadmap M16.3,
//! ADR-0130).
//!
//! A replay holds each tick's actions, so whatever the game does from them
//! happens again when it plays. The pointer, the wheel and typed text are
//! not actions: a slot dropped onto with the mouse, or a ship named in a
//! text field, would not replay. So the game makes each such change a
//! command of its own type, which a replay records beside the tick's
//! actions and plays back in place of the live ones.

use std::any::type_name;

use nadir_ecs::World;

/// A change to the game that the player asks for through a UI or the
/// pointer, as the game's own type, usually an enum of every such change:
/// an item moved from one slot to another, a menu's choice, a ship's new
/// name. A game sends each through [`PlayerCommands`] in place of making
/// the change where its UI sees it, and makes it where it reads the tick's
/// commands, so that a replay makes it again.
///
/// The bytes are the game's own: write what [`PlayerCommand::decode`]
/// needs, little endian, and nothing that differs from run to run, such as
/// an address or an [`Entity`](nadir_ecs::Entity), whose generation a
/// replay need not give the same. Name things by the game's own ids.
pub trait PlayerCommand: Sized + Send + Sync + 'static {
    /// Writes this command's bytes at the end of `out`.
    fn encode(&self, out: &mut Vec<u8>);

    /// Reads a command from `bytes`, as [`PlayerCommand::encode`] wrote it,
    /// or `None` if they are not one. A replay whose command cannot be read
    /// ends there, as [`Replay::Failed`](crate::Replay::Failed).
    fn decode(bytes: &[u8]) -> Option<Self>;
}

/// The bytes of a command's length, before its own, in a tick's commands.
const LENGTH: usize = 4;

/// The player's commands of the tick that runs: a resource that
/// [`App::add_player_commands`](crate::App::add_player_commands) adds for
/// the game's [`PlayerCommand`] type.
///
/// # How a tick uses it
///
/// 1. A tick system, such as the one that runs the game's UI, sends each
///    command with [`PlayerCommands::send`].
/// 2. A later tick system, in the same or a later stage, makes each change
///    of [`PlayerCommands::iter`].
/// 3. To record a replay, a system at the end of the tick, in
///    [`FixedStage::Cleanup`](nadir_ecs::FixedStage::Cleanup) after the
///    game's others, writes them with [`PlayerCommands::encode`] into the
///    tick's record
///    ([`InputRecorder::record_with`](nadir_input::InputRecorder::record_with),
///    of a recorder made by `InputRecorder::with_commands`).
///
/// After each tick, the commands are cleared. Those sent by a frame system
/// wait for the next tick.
///
/// While [`App::play_replay`](crate::App::play_replay) plays a replay,
/// each tick's commands are the replay's: [`PlayerCommands::send`] drops
/// the live ones, as the actions' state is the replay's and not the live
/// input's. Once the replay ends, the live ones are sent again.
///
/// # Example
///
/// ```
/// use nadir::PlayerCommand;
///
/// /// The player moved cargo from one hold to another.
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// struct MoveCargo {
///     from: u16,
///     to: u16,
/// }
///
/// impl PlayerCommand for MoveCargo {
///     fn encode(&self, out: &mut Vec<u8>) {
///         out.extend_from_slice(&self.from.to_le_bytes());
///         out.extend_from_slice(&self.to.to_le_bytes());
///     }
///
///     fn decode(bytes: &[u8]) -> Option<Self> {
///         let [a, b, c, d] = *bytes else {
///             return None;
///         };
///         Some(Self {
///             from: u16::from_le_bytes([a, b]),
///             to: u16::from_le_bytes([c, d]),
///         })
///     }
/// }
///
/// let mut bytes = Vec::new();
/// MoveCargo { from: 2, to: 5 }.encode(&mut bytes);
/// assert_eq!(MoveCargo::decode(&bytes), Some(MoveCargo { from: 2, to: 5 }));
/// ```
///
/// # Cost
///
/// It keeps its memory from tick to tick: sending, clearing and encoding
/// allocate nothing once it has held as many, though a command's own
/// `decode` may.
#[derive(Clone, Debug)]
pub struct PlayerCommands<C> {
    /// The tick's commands, and those sent since the last tick ended.
    now: Vec<C>,
    /// The replay's next tick's, read ahead.
    next: Vec<C>,
    /// Whether a replay plays, and the live commands are dropped.
    replaying: bool,
}

impl<C: PlayerCommand> PlayerCommands<C> {
    pub(crate) fn new() -> Self {
        Self {
            now: Vec::new(),
            next: Vec::new(),
            replaying: false,
        }
    }

    /// Sends `command`, for the tick's systems that come after to read; or
    /// drops it while a replay plays, whose own commands the tick reads.
    pub fn send(&mut self, command: C) {
        if !self.replaying {
            self.now.push(command);
        }
    }

    /// The tick's commands, in the order they were sent.
    pub fn iter(&self) -> std::slice::Iter<'_, C> {
        self.now.iter()
    }

    /// How many commands the tick has.
    pub fn len(&self) -> usize {
        self.now.len()
    }

    /// Whether the tick has no commands.
    pub fn is_empty(&self) -> bool {
        self.now.is_empty()
    }

    /// Whether a replay plays: the tick's commands are the replay's, and
    /// those sent are dropped.
    pub fn replaying(&self) -> bool {
        self.replaying
    }

    /// Writes the tick's commands at the end of `out`, for a replay: each
    /// one's length, as a `u32` little endian, then its bytes. The player
    /// reads them back with each one's [`PlayerCommand::decode`].
    ///
    /// # Panics
    ///
    /// If one command's bytes are more than `u32::MAX`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        for command in &self.now {
            let at = out.len();
            out.extend_from_slice(&[0; LENGTH]);
            command.encode(out);
            let Ok(length) = u32::try_from(out.len() - at - LENGTH) else {
                panic!("a command of `{}` takes 4 GiB or more", type_name::<C>());
            };
            out[at..at + LENGTH].copy_from_slice(&length.to_le_bytes());
        }
    }

    /// Reads the replay's next tick's commands from `bytes`, as
    /// [`PlayerCommands::encode`] wrote them; on failure, where in `bytes`
    /// the command that cannot be read starts, its length included.
    fn read_next(&mut self, bytes: &[u8]) -> Result<(), usize> {
        self.next.clear();
        let mut at = 0;
        while at < bytes.len() {
            let start = at;
            let length = bytes[at..]
                .first_chunk::<LENGTH>()
                .and_then(|length| usize::try_from(u32::from_le_bytes(*length)).ok())
                .ok_or(start)?;
            at += LENGTH;
            let command = bytes[at..].get(..length).and_then(C::decode).ok_or(start)?;
            self.next.push(command);
            at += length;
        }
        Ok(())
    }

    /// Makes the replay's next tick's commands the tick's.
    fn take_next(&mut self) {
        std::mem::swap(&mut self.now, &mut self.next);
        self.next.clear();
    }
}

/// What the app does with the game's [`PlayerCommands`] without knowing
/// their type: functions of the type that
/// [`App::add_player_commands`](crate::App::add_player_commands) added.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CommandHooks {
    /// The type, for messages.
    pub(crate) set: &'static str,
    /// Reads a replay's next tick's commands, as
    /// [`PlayerCommands::read_next`].
    pub(crate) read_next: fn(&World, &[u8]) -> Result<(), usize>,
    /// Makes the next tick's commands the tick's.
    pub(crate) take_next: fn(&World),
    /// Clears the tick's commands, after it.
    pub(crate) end_tick: fn(&World),
    /// Says whether a replay plays.
    pub(crate) set_replaying: fn(&World, bool),
}

impl CommandHooks {
    pub(crate) fn of<C: PlayerCommand>() -> Self {
        Self {
            set: type_name::<C>(),
            read_next: |world, bytes| world.resource_mut::<PlayerCommands<C>>().read_next(bytes),
            take_next: |world| world.resource_mut::<PlayerCommands<C>>().take_next(),
            end_tick: |world| world.resource_mut::<PlayerCommands<C>>().now.clear(),
            set_replaying: |world, replaying| {
                world.resource_mut::<PlayerCommands<C>>().replaying = replaying;
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A command of one byte, or of none: `Skip`.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Cmd {
        Pick(u8),
        Skip,
    }

    impl PlayerCommand for Cmd {
        fn encode(&self, out: &mut Vec<u8>) {
            if let Cmd::Pick(slot) = self {
                out.push(*slot);
            }
        }

        fn decode(bytes: &[u8]) -> Option<Self> {
            match *bytes {
                [] => Some(Cmd::Skip),
                [slot] => Some(Cmd::Pick(slot)),
                _ => None,
            }
        }
    }

    fn sent(commands: &[Cmd]) -> PlayerCommands<Cmd> {
        let mut queue = PlayerCommands::new();
        for &command in commands {
            queue.send(command);
        }
        queue
    }

    #[test]
    fn commands_are_framed_by_their_lengths() {
        let mut out = vec![0xaa];
        sent(&[Cmd::Pick(7), Cmd::Skip, Cmd::Pick(9)]).encode(&mut out);
        assert_eq!(
            out,
            [0xaa, 1, 0, 0, 0, 7, 0, 0, 0, 0, 1, 0, 0, 0, 9],
            "appended after what `out` held"
        );
        let mut none = Vec::new();
        sent(&[]).encode(&mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn commands_read_back_as_they_were_sent() {
        let commands = [Cmd::Pick(7), Cmd::Skip, Cmd::Pick(255)];
        let mut bytes = Vec::new();
        sent(&commands).encode(&mut bytes);
        let mut queue = PlayerCommands::<Cmd>::new();
        assert_eq!(queue.read_next(&bytes), Ok(()));
        assert!(queue.is_empty(), "read ahead, not yet the tick's");
        queue.take_next();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), commands);
        assert_eq!(queue.len(), 3);
        // The next tick has none until read.
        queue.take_next();
        assert!(queue.is_empty());
    }

    #[test]
    fn a_command_that_cannot_be_read_says_where_it_starts() {
        let mut queue = PlayerCommands::<Cmd>::new();
        // The second command's length is cut short.
        assert_eq!(queue.read_next(&[1, 0, 0, 0, 7, 2, 0]), Err(5));
        // The second command says 3 bytes, but 1 follows.
        assert_eq!(queue.read_next(&[0, 0, 0, 0, 3, 0, 0, 0, 1]), Err(4));
        // The first command is 2 bytes, which `Cmd` does not read.
        assert_eq!(queue.read_next(&[2, 0, 0, 0, 1, 2]), Err(0));
        // A length past the address space, or past the bytes.
        assert_eq!(queue.read_next(&[0xff, 0xff, 0xff, 0xff]), Err(0));
        // Nothing is none.
        assert_eq!(queue.read_next(&[]), Ok(()));
        queue.take_next();
        assert!(queue.is_empty());
    }

    #[test]
    fn a_replay_s_commands_replace_the_live_ones() {
        let mut queue = sent(&[Cmd::Pick(1)]);
        queue.replaying = true;
        queue.send(Cmd::Pick(2));
        assert_eq!(queue.len(), 1, "dropped while a replay plays");
        assert!(queue.replaying());
        let mut bytes = Vec::new();
        sent(&[Cmd::Pick(3)]).encode(&mut bytes);
        assert_eq!(queue.read_next(&bytes), Ok(()));
        queue.take_next();
        assert_eq!(queue.iter().copied().collect::<Vec<_>>(), [Cmd::Pick(3)]);
    }
}
