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

//! [`Inbox`]: the studio's end of a channel that a thread of its own sends
//! on. The studio is a resource of the engine's ECS world, which threads
//! can share, so all that it holds must be `Sync`, and a [`Receiver`] is
//! not.

use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::{Mutex, PoisonError};

/// The end of a channel that the studio reads once a frame.
pub(crate) struct Inbox<T>(Mutex<Receiver<T>>);

impl<T> Inbox<T> {
    /// The next message, without waiting for one, as
    /// [`Receiver::try_recv`] gives it.
    pub(crate) fn try_recv(&self) -> Result<T, TryRecvError> {
        // Nothing panics while holding it.
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_recv()
    }
}

/// A channel with room for `room` messages: its sender, which waits while
/// it is full, and the studio's end of it.
pub(crate) fn inbox<T>(room: usize) -> (SyncSender<T>, Inbox<T>) {
    let (sender, receiver) = mpsc::sync_channel(room);
    (sender, Inbox(Mutex::new(receiver)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inbox_gives_what_was_sent_in_order_until_its_sender_is_gone() {
        let (sender, inbox) = inbox(2);
        assert_eq!(inbox.try_recv(), Err(TryRecvError::Empty));
        sender.send(1).expect("room for two");
        sender.send(2).expect("room for two");
        assert!(sender.try_send(3).is_err(), "no room for a third");
        assert_eq!(inbox.try_recv(), Ok(1));
        assert_eq!(inbox.try_recv(), Ok(2));
        drop(sender);
        assert_eq!(inbox.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_sender_that_waits_for_room_ends_once_the_inbox_is_dropped() {
        let (sender, inbox) = inbox(1);
        sender.send(1).expect("room for one");
        let waiting = std::thread::spawn(move || sender.send(2));
        drop(inbox);
        assert!(waiting.join().expect("it does not panic").is_err());
    }
}
