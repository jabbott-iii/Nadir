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

//! Crash dumps: what the process was doing when it crashed in a way that no
//! panic reports, written on Windows as a minidump (`docs/05-release.md`,
//! "Crash reporting").

#[cfg(not(target_os = "windows"))]
use core::convert::Infallible;
use core::fmt;
#[cfg(not(target_os = "windows"))]
use core::marker::PhantomData;
use std::fs::File;

use crate::PlatformError;

/// A crash's minidump, not written yet: what the handler that
/// [`set_crash_dump_handler`] sets is given when the process crashes.
///
/// Only Windows makes one. It lives only while the handler runs.
pub struct CrashDump<'a> {
    #[cfg(target_os = "windows")]
    pub(crate) inner: crate::windows::Dump<'a>,
    #[cfg(not(target_os = "windows"))]
    inner: (Infallible, PhantomData<&'a ()>),
}

impl CrashDump<'_> {
    /// Writes the minidump into `file`, with `comment` in it as its comment,
    /// which debuggers show when they open the dump. Open `file` for reading
    /// and writing.
    ///
    /// The dump holds every thread's stack and registers, the exception and
    /// the thread that raised it, and the program's modules, each by its
    /// file's name alone: their folders, which can hold the player's user
    /// name, stay out (ADR-0098).
    ///
    /// # Errors
    ///
    /// [`PlatformError::CallFailed`] if the system did not write it, whose
    /// reason is logged.
    pub fn write(&self, file: &File, comment: &str) -> Result<(), PlatformError> {
        #[cfg(target_os = "windows")]
        {
            self.inner.write(file, comment)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = (file, comment);
            match self.inner.0 {}
        }
    }
}

impl fmt::Debug for CrashDump<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CrashDump").finish_non_exhaustive()
    }
}

/// Has `handler` called when the process crashes in a way that no panic
/// reports, such as an access violation or a stack overflow, to write the
/// crash's [`CrashDump`]. A second call replaces the handler.
///
/// - On Windows it sets the filter of the exceptions that nothing handles,
///   which Windows calls on the thread that crashed. That thread waits while
///   `handler` runs on a thread of this crate's own, started now, with stack
///   to spare; then the process ends, with the exception's code as its exit
///   code, and without Windows Error Reporting. A thread that crashes
///   meanwhile waits too. If the handler takes more than 30 seconds, the
///   process ends without waiting for it. A filter set before is replaced,
///   and never called. Windows does not call the filter while a debugger is
///   attached.
/// - On Linux and macOS it does nothing, and returns `Ok`: there, the
///   system's own crash reporting keeps native crashes (core dumps, and
///   macOS's crash reports).
///
/// Panics are not native crashes: a panic hook reports them. Neither is
/// [`std::process::abort`], which ends the process on Windows without
/// calling the filter.
///
/// The handler runs in a process that has crashed: the thread that crashed
/// may hold a lock, or have left data half changed. Make it take only what
/// it needs, and no lock that the crashed thread could hold.
///
/// # Errors
///
/// On Windows: [`PlatformError::LibraryNotFound`] or
/// [`PlatformError::MissingSymbols`] if DbgHelp, which writes the dumps,
/// cannot be loaded from the system's folder; [`PlatformError::CallFailed`]
/// if the thread could not be started. Then no filter is set.
pub fn set_crash_dump_handler(
    handler: impl Fn(&CrashDump<'_>) + Send + Sync + 'static,
) -> Result<(), PlatformError> {
    #[cfg(target_os = "windows")]
    {
        crate::windows::set_crash_dump_handler(Box::new(handler))
    }
    #[cfg(not(target_os = "windows"))]
    {
        drop(handler);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On Windows, DbgHelp loads, the thread starts and the filter is set,
    /// twice; Linux and macOS take the handler and drop it. What the filter
    /// does is checked by the engine's crash tests, in a child process that
    /// crashes.
    #[test]
    fn the_handler_is_set_on_every_system() {
        assert_eq!(set_crash_dump_handler(|_| {}), Ok(()));
        assert_eq!(set_crash_dump_handler(|_| {}), Ok(()));
    }
}
