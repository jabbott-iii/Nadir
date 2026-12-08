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

//! Crash dumps on Windows: a filter of the exceptions that nothing handles,
//! which has a thread of its own call the game's handler, which writes the
//! minidump through DbgHelp (ADR-0098).
//!
//! The thread is started when the handler is set, so that a crash needs no
//! new thread, and no allocation on the thread that crashed: that thread
//! only takes a lock, wakes the writer, and waits. It can have little stack
//! left, after a stack overflow, while writing a dump takes much more.

use core::ptr;
use std::fs::File;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use nadir_core::log::warn;
use nadir_sys::windows::dbghelp::{
    CommentStreamW, DBGHELP_DLL, DbgHelp, MINIDUMP_EXCEPTION_INFORMATION, MINIDUMP_TYPE,
    MINIDUMP_USER_STREAM, MINIDUMP_USER_STREAM_INFORMATION, MiniDumpFilterModulePaths,
    MiniDumpNormal,
};
use nadir_sys::windows::kernel32::{
    EXCEPTION_EXECUTE_HANDLER, EXCEPTION_POINTERS, GetCurrentProcess, GetCurrentProcessId,
    GetCurrentThreadId, SetUnhandledExceptionFilter,
};
use nadir_sys::windows::types::FALSE;

use super::xinput::Module;
use crate::{CrashDump, PlatformError};

/// How long a thread that crashed waits for its dump before the process
/// ends without it. Writing a dump takes far less: only a handler that
/// hangs, as on a lock that the crashed thread holds, waits this long.
const WAIT: Duration = Duration::from_secs(30);

/// What a dump holds (ADR-0098): every thread's stack and registers, and the
/// modules by their files' names alone, without their folders, which can
/// hold the player's user name.
const DUMP_TYPE: MINIDUMP_TYPE = MiniDumpNormal | MiniDumpFilterModulePaths;

/// What the game gives to write a crash's dump.
type Handler = Box<dyn Fn(&CrashDump<'_>) + Send + Sync>;

/// DbgHelp and the handler, loaded and set once, for the process's life.
static DUMPER: OnceLock<Result<Dumper, PlatformError>> = OnceLock::new();

/// The writer's thread, started once.
static WRITER: OnceLock<Result<(), PlatformError>> = OnceLock::new();

/// Sets the handler, and on the first call loads DbgHelp, starts the
/// writer's thread and sets the filter ([`crate::set_crash_dump_handler`]).
pub(crate) fn set_crash_dump_handler(handler: Handler) -> Result<(), PlatformError> {
    let dumper: &'static Dumper = DUMPER
        .get_or_init(Dumper::load)
        .as_ref()
        .map_err(Clone::clone)?;
    *lock(&dumper.handler) = Some(handler);
    WRITER
        .get_or_init(|| {
            thread::Builder::new()
                .name("crash-dumps".to_string())
                .spawn(|| dumper.serve())
                .map(drop)
                .map_err(|_| PlatformError::CallFailed {
                    call: "CreateThread",
                })
        })
        .clone()?;
    // Set at each call, in case another library has set one of its own
    // since. The filter it replaces is not called: the process ends once the
    // dump is written.
    let _replaced = SetUnhandledExceptionFilter(Some(filter));
    Ok(())
}

/// What the filter and the writer share.
struct Dumper {
    dbghelp: DbgHelp,
    handler: Mutex<Option<Handler>>,
    /// Where the process's crash is.
    crash: Mutex<Crash>,
    /// Wakes the writer when a crash is raised, and the crashed thread when
    /// its dump is written.
    changed: Condvar,
    /// The writer's thread id, once it runs, or 0.
    writer: AtomicU32,
}

/// Where the process's one crash is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Crash {
    /// No thread has crashed.
    None,
    /// A thread crashed, and waits for its dump.
    Raised {
        /// The id of the thread that crashed.
        thread: u32,
        /// The address of what its filter was given, an
        /// `EXCEPTION_POINTERS`, which stays where it is while the thread
        /// waits.
        pointers: usize,
    },
    /// The handler is done, whatever it wrote.
    Dumped,
}

impl Dumper {
    /// Loads DbgHelp from the system's folder.
    fn load() -> Result<Self, PlatformError> {
        let module =
            Module::system(DBGHELP_DLL).map_err(|error| PlatformError::LibraryNotFound {
                library: DBGHELP_DLL,
                reason: error.to_string(),
            })?;
        // SAFETY: the module is DbgHelp, which the table was written for,
        // and it is never freed.
        let dbghelp =
            unsafe { DbgHelp::load(&module) }.map_err(|missing| PlatformError::MissingSymbols {
                library: DBGHELP_DLL,
                symbols: missing.names,
            })?;
        Ok(Self {
            dbghelp,
            handler: Mutex::new(None),
            crash: Mutex::new(Crash::None),
            changed: Condvar::new(),
            writer: AtomicU32::new(0),
        })
    }

    /// The writer's thread: waits for a crash, has the handler write its
    /// dump, then wakes the thread that crashed.
    fn serve(&self) {
        // Read only by `raise` on this same thread, to see that the writer
        // itself crashed: no other ordering is needed.
        self.writer.store(GetCurrentThreadId(), Ordering::Relaxed);
        let crash = self
            .changed
            .wait_while(lock(&self.crash), |crash| {
                !matches!(crash, Crash::Raised { .. })
            })
            .unwrap_or_else(PoisonError::into_inner);
        let raised = *crash;
        drop(crash);
        if let Crash::Raised { thread, pointers } = raised {
            let dump = CrashDump {
                inner: Dump {
                    dbghelp: &self.dbghelp,
                    thread,
                    pointers,
                },
            };
            if let Some(handler) = lock(&self.handler).as_ref() {
                // A handler that panics still lets the crashed thread end the
                // process: the panic's report is all there is of it.
                let _ = panic::catch_unwind(AssertUnwindSafe(|| handler(&dump)));
            }
        }
        *lock(&self.crash) = Crash::Dumped;
        self.changed.notify_all();
    }

    /// What the filter does on the thread that crashed, given `pointers`:
    /// wakes the writer, and waits until the dump is written, or for
    /// [`WAIT`]. A thread that crashes while another's dump is written waits
    /// for it too.
    fn raise(&self, pointers: *mut EXCEPTION_POINTERS) {
        let thread = GetCurrentThreadId();
        if thread == self.writer.load(Ordering::Relaxed) {
            // The writer crashed: nobody is left to wait for.
            return;
        }
        let mut crash = lock(&self.crash);
        if *crash == Crash::None {
            *crash = Crash::Raised {
                thread,
                pointers: pointers.expose_provenance(),
            };
            self.changed.notify_all();
        }
        // The process ends after this whether or not the dump was written.
        let _ = self
            .changed
            .wait_timeout_while(crash, WAIT, |crash| *crash != Crash::Dumped);
    }
}

/// The filter of the exceptions that nothing handles: has the crash's dump
/// written, then ends the process, with no other handler and no Windows
/// Error Reporting (ADR-0098).
extern "system" fn filter(pointers: *mut EXCEPTION_POINTERS) -> i32 {
    if let Some(Ok(dumper)) = DUMPER.get() {
        dumper.raise(pointers);
    }
    EXCEPTION_EXECUTE_HANDLER
}

/// A crash, for [`CrashDump`]: what the writer is given.
pub(crate) struct Dump<'a> {
    dbghelp: &'a DbgHelp,
    /// The id of the thread that crashed.
    thread: u32,
    /// The address of what its filter was given.
    pointers: usize,
}

impl Dump<'_> {
    /// Writes the minidump into `file`, with `comment` as its comment
    /// ([`CrashDump::write`]).
    pub(crate) fn write(&self, file: &File, comment: &str) -> Result<(), PlatformError> {
        let failed = PlatformError::CallFailed {
            call: "MiniDumpWriteDump",
        };
        // In UTF-16, with its NUL, as `CommentStreamW` holds it.
        let mut text: Vec<u16> = comment.encode_utf16().chain([0]).collect();
        let Some(size) = text
            .len()
            .checked_mul(2)
            .and_then(|bytes| u32::try_from(bytes).ok())
        else {
            warn!("the crash dump's comment is too long to write");
            return Err(failed);
        };
        let mut stream = MINIDUMP_USER_STREAM {
            Type: CommentStreamW,
            BufferSize: size,
            Buffer: text.as_mut_ptr().cast(),
        };
        let streams = MINIDUMP_USER_STREAM_INFORMATION {
            UserStreamCount: 1,
            UserStreamArray: &raw mut stream,
        };
        let exception = MINIDUMP_EXCEPTION_INFORMATION {
            ThreadId: self.thread,
            ExceptionPointers: ptr::with_exposed_provenance_mut(self.pointers),
            ClientPointers: FALSE,
        };
        let (process, id, handle) = (
            GetCurrentProcess(),
            GetCurrentProcessId(),
            file.as_raw_handle(),
        );
        // SAFETY: the process is this one, by the handle that stands for it,
        // which can read all of it, and `handle` is `file`'s, open while it
        // is borrowed. The three structs live until the call returns, and the
        // stream's buffer holds `size` bytes. `pointers` is what the filter
        // was given on the thread `thread`, which waits in the filter until
        // this `Dump`, which lives only while the handler runs, is gone, or
        // `WAIT` passes and the process ends. This thread is the engine's
        // only caller of DbgHelp, once. Std's backtraces call DbgHelp's
        // symbol functions under a lock of their own, which this cannot take:
        // one captured on another thread at the moment of a crash is the one
        // case left (ADR-0098).
        let written = unsafe {
            (self.dbghelp.MiniDumpWriteDump)(
                process,
                id,
                handle,
                DUMP_TYPE,
                &raw const exception,
                &raw const streams,
                ptr::null(),
            )
        };
        if written == FALSE {
            warn!(
                "MiniDumpWriteDump did not write the crash dump: {}",
                io::Error::last_os_error()
            );
            return Err(failed);
        }
        Ok(())
    }
}

/// `mutex`'s value, whatever a panic did while it was held: nothing here
/// leaves one half changed.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
