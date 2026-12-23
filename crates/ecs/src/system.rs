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

//! The system that is running on each thread: its name, for panic messages,
//! what it may borrow, and where its commands go.

use std::cell::{Cell, RefCell};
use std::ptr;
use std::sync::Arc;

use crate::{Access, World};

/// What [`current_system`] says outside any system.
const NONE: &str = "(none)";

thread_local! {
    /// The running system's name. A constant start and no destructor, so
    /// reading it never fails or allocates.
    static CURRENT: Cell<&'static str> = const { Cell::new(NONE) };
    /// What the schedule gave the running system, if anything.
    static GRANT: RefCell<Option<Grant>> = const { RefCell::new(None) };
}

/// What the schedule gives a system for as long as it runs.
pub(crate) struct Grant {
    /// The address of the world it runs on. A world of the system's own is
    /// not the schedule's concern.
    world: usize,
    /// What it may borrow: anything, if `None`.
    access: Option<Arc<Access>>,
    /// The world's queue that its commands go to.
    queue: usize,
}

impl Grant {
    pub(crate) fn new(world: &World, access: Option<Arc<Access>>, queue: usize) -> Self {
        Self {
            world: address(world),
            access,
            queue,
        }
    }
}

fn address(world: &World) -> usize {
    ptr::from_ref(world).addr()
}

/// The place in `world` of the queue for the running system's commands: 0,
/// the world's own, unless the schedule gave it another.
pub(crate) fn current_queue(world: &World) -> usize {
    GRANT.with_borrow(|grant| match grant {
        Some(grant) if grant.world == address(world) => grant.queue,
        _ => 0,
    })
}

/// Whether the running system may do to `world` what `covers` asks of its
/// access. Outside a system, and in one with no access, it may.
pub(crate) fn may(world: &World, covers: impl FnOnce(&Access) -> bool) -> bool {
    GRANT.with_borrow(|grant| match grant {
        Some(Grant {
            world: on,
            access: Some(access),
            ..
        }) if *on == address(world) => covers(access),
        _ => true,
    })
}

/// Keeps a system's [`Grant`] until it is dropped. The one before it comes
/// back then, also when the system panics.
pub(crate) struct GrantScope {
    previous: Option<Grant>,
}

impl GrantScope {
    pub(crate) fn enter(grant: Grant) -> Self {
        Self {
            previous: GRANT.replace(Some(grant)),
        }
    }
}

impl Drop for GrantScope {
    fn drop(&mut self) {
        GRANT.set(self.previous.take());
    }
}

/// The name of the system running on this thread, or `(none)`.
pub(crate) fn current_system() -> &'static str {
    CURRENT.with(Cell::get)
}

/// Names the running system until it is dropped. The name before it comes
/// back then, also when the system panics.
pub(crate) struct SystemScope {
    previous: &'static str,
}

impl SystemScope {
    pub(crate) fn enter(name: &'static str) -> Self {
        Self {
            previous: CURRENT.with(|current| current.replace(name)),
        }
    }
}

impl Drop for SystemScope {
    fn drop(&mut self) {
        CURRENT.with(|current| current.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    #[test]
    fn a_scope_names_the_system_until_it_ends_even_in_a_panic() {
        assert_eq!(current_system(), NONE);
        {
            let _outer = SystemScope::enter("outer");
            assert_eq!(current_system(), "outer");
            let caught = catch_unwind(AssertUnwindSafe(|| {
                let _inner = SystemScope::enter("inner");
                assert_eq!(current_system(), "inner");
                panic!("the system fails");
            }));
            assert!(caught.is_err());
            assert_eq!(current_system(), "outer");
        }
        assert_eq!(current_system(), NONE);
    }
}
