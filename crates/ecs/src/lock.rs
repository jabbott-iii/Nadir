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

//! [`Lock`]: what the world keeps each storage, each resource, its entities
//! and its commands behind, and [`Res`] and [`ResMut`], the borrows that
//! games hold.
//!
//! A `RefCell` that threads can share: a borrow that conflicts with another
//! fails, and never waits. Waiting would hide the conflict, or hang when the
//! other borrow is the same thread's. Only what the world holds inside one
//! call of its own, and never hands out, is waited for.

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};

/// A value borrowed at run time, by any number of readers or one writer.
#[derive(Default)]
pub(crate) struct Lock<T>(RwLock<T>);

impl<T> Lock<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self(RwLock::new(value))
    }

    /// Borrows the value to read it, or gives `None` while it is borrowed
    /// to be changed.
    pub(crate) fn read(&self) -> Option<Res<'_, T>> {
        match self.0.try_read() {
            Ok(value) => Some(Res(value)),
            // A panic ended a borrow. The value is as the panic left it, as
            // a `RefCell`'s would be.
            Err(TryLockError::Poisoned(value)) => Some(Res(value.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Borrows the value to change it, or gives `None` while it is
    /// borrowed.
    pub(crate) fn write(&self) -> Option<ResMut<'_, T>> {
        match self.0.try_write() {
            Ok(value) => Some(ResMut(value)),
            Err(TryLockError::Poisoned(value)) => Some(ResMut(value.into_inner())),
            Err(TryLockError::WouldBlock) => None,
        }
    }

    /// Borrows the value to read it, after waiting for whoever changes it.
    ///
    /// Only for a value that every borrow lets go before the call that made
    /// it returns: a thread that holds one waits for itself forever.
    pub(crate) fn wait_to_read(&self) -> Res<'_, T> {
        Res(self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Borrows the value to change it, after waiting for whoever uses it.
    /// Only for values as [`Lock::wait_to_read`] says.
    pub(crate) fn wait_to_write(&self) -> ResMut<'_, T> {
        ResMut(self.0.write().unwrap_or_else(PoisonError::into_inner))
    }

    /// The value, with nothing else borrowing it: this takes no lock.
    pub(crate) fn get_mut(&mut self) -> &mut T {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A resource, borrowed to read: [`World::resource`](crate::World::resource).
/// The borrow ends when this is dropped.
pub struct Res<'a, R>(RwLockReadGuard<'a, R>);

impl<R> Deref for Res<'_, R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.0
    }
}

impl<R: fmt::Debug> fmt::Debug for Res<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        R::fmt(self, f)
    }
}

/// A resource, borrowed to change:
/// [`World::resource_mut`](crate::World::resource_mut). The borrow ends when
/// this is dropped.
pub struct ResMut<'a, R>(RwLockWriteGuard<'a, R>);

impl<R> Deref for ResMut<'_, R> {
    type Target = R;

    fn deref(&self) -> &R {
        &self.0
    }
}

impl<R> DerefMut for ResMut<'_, R> {
    fn deref_mut(&mut self) -> &mut R {
        &mut self.0
    }
}

impl<R: fmt::Debug> fmt::Debug for ResMut<'_, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        R::fmt(self, f)
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    #[test]
    fn readers_share_a_value_and_a_writer_has_it_alone() {
        let lock = Lock::new(1);
        {
            let first = lock.read().expect("free");
            let second = lock.read().expect("read by others only");
            assert_eq!((*first, *second), (1, 1));
            assert!(lock.write().is_none(), "it is read");
        }
        {
            let mut writer = lock.write().expect("free again");
            *writer += 1;
            assert!(lock.read().is_none(), "it is being changed");
            assert!(lock.write().is_none(), "it is being changed");
        }
        assert_eq!(*lock.read().expect("free again"), 2);
    }

    #[test]
    fn another_threads_borrow_conflicts_without_waiting() {
        let lock = Lock::new(1);
        let writer = lock.write().expect("free");
        std::thread::scope(|scope| {
            let other = scope.spawn(|| (lock.read().is_none(), lock.write().is_none()));
            assert_eq!(other.join().expect("it returns"), (true, true));
        });
        drop(writer);
        std::thread::scope(|scope| {
            let _reader = lock.read().expect("free");
            let other = scope.spawn(|| (lock.read().map(|n| *n), lock.write().is_none()));
            assert_eq!(other.join().expect("it returns"), (Some(1), true));
        });
    }

    #[test]
    fn a_value_is_still_there_after_a_panic_while_it_was_changed() {
        let mut lock = Lock::new(1);
        let caught = catch_unwind(AssertUnwindSafe(|| {
            let mut writer = lock.write().expect("free");
            *writer = 2;
            panic!("the system fails");
        }));
        assert!(caught.is_err());
        assert_eq!(lock.read().map(|n| *n), Some(2));
        assert_eq!(lock.write().map(|n| *n), Some(2));
        assert_eq!(*lock.get_mut(), 2);
    }

    #[test]
    fn a_borrow_shows_as_its_value() {
        let lock = Lock::new([1, 2]);
        assert_eq!(format!("{:?}", lock.read().expect("free")), "[1, 2]");
        assert_eq!(format!("{:?}", lock.write().expect("free")), "[1, 2]");
    }
}
