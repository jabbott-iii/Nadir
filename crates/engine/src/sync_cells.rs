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

//! For tests: a `Cell` and a `RefCell` that can be in a resource, which is
//! `Sync`. A test shares one, in an `Arc`, with the systems of its app.

use std::sync::{Mutex, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// A [`Cell`](std::cell::Cell) that threads can share.
#[derive(Debug, Default)]
pub(crate) struct SyncCell<T>(Mutex<T>);

impl<T> SyncCell<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    pub(crate) fn set(&self, value: T) {
        *self.0.lock().expect("no test panics while it holds it") = value;
    }
}

impl<T: Copy> SyncCell<T> {
    pub(crate) fn get(&self) -> T {
        *self.0.lock().expect("no test panics while it holds it")
    }
}

impl<T: Default> SyncCell<T> {
    pub(crate) fn take(&self) -> T {
        std::mem::take(&mut *self.0.lock().expect("no test panics while it holds it"))
    }
}

/// A [`RefCell`](std::cell::RefCell) that threads can share: a borrow that
/// conflicts with another panics.
#[derive(Debug, Default)]
pub(crate) struct SyncRefCell<T>(RwLock<T>);

impl<T> SyncRefCell<T> {
    pub(crate) const fn new(value: T) -> Self {
        Self(RwLock::new(value))
    }

    pub(crate) fn borrow(&self) -> RwLockReadGuard<'_, T> {
        self.0.try_read().expect("it is not being changed")
    }

    pub(crate) fn borrow_mut(&self) -> RwLockWriteGuard<'_, T> {
        self.0.try_write().expect("it is not borrowed")
    }
}
