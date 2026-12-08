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

//! DbgHelp, whose `MiniDumpWriteDump` writes a minidump: a file of a
//! process's threads, their stacks and registers, and its modules, which a
//! debugger reads later.
//!
//! It is not linked. `nadir-platform` loads [`DBGHELP_DLL`] from the
//! system's folder while the program runs, and looks its function up through
//! the [`DbgHelp`] table, so that a machine without it plays on, without
//! crash dumps.
//!
//! Sources: `minidumpapiset.h` of the Windows SDK, which `DbgHelp.h`
//! includes, and Microsoft Learn's page on `MiniDumpWriteDump`.
//!
//! # Layouts
//!
//! `minidumpapiset.h` packs its structs to 4 bytes (`#include
//! <pshpack4.h>`), so a pointer after a 4-byte field starts at offset 4,
//! not 8, and each struct is aligned to 4. The sizes and offsets asserted
//! here were worked out from the declarations by those rules for 64-bit
//! Windows, and have not been checked against the SDK headers yet.

// The types, fields and parameters keep the names their headers give them,
// so that each one can be compared with its header.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

use core::ffi::c_void;
use core::mem::offset_of;

use super::kernel32::EXCEPTION_POINTERS;
use super::types::{BOOL, HANDLE};
use crate::dynlib::dynlib;

/// The DLL, in the system's folder.
pub const DBGHELP_DLL: &str = "dbghelp.dll";

/// What a minidump holds: a C enum, of `int`.
/// `minidumpapiset.h`: `typedef enum _MINIDUMP_TYPE { ... } MINIDUMP_TYPE;`
pub type MINIDUMP_TYPE = i32;

/// Every thread's stack and registers, and the list of modules: the least
/// a dump holds.
/// `minidumpapiset.h`: `MiniDumpNormal = 0x00000000,`
pub const MiniDumpNormal: MINIDUMP_TYPE = 0x0000_0000;

/// Keeps the modules' folders out of the dump: each module is named by its
/// file alone.
/// `minidumpapiset.h`: `MiniDumpFilterModulePaths = 0x00000080,`
pub const MiniDumpFilterModulePaths: MINIDUMP_TYPE = 0x0000_0080;

/// The type of a stream of text that a dump's writer adds, in UTF-16 and
/// ending with a NUL, which debuggers show when they open the dump. A value
/// of the C enum `MINIDUMP_STREAM_TYPE`, as [`MINIDUMP_USER_STREAM::Type`]
/// takes it.
/// `minidumpapiset.h`: `CommentStreamW = 11,`
pub const CommentStreamW: u32 = 11;

/// Which thread raised the exception that a dump is written for, and where
/// its record and registers are.
/// `minidumpapiset.h`: `typedef struct _MINIDUMP_EXCEPTION_INFORMATION {
/// DWORD ThreadId; PEXCEPTION_POINTERS ExceptionPointers; BOOL
/// ClientPointers; } MINIDUMP_EXCEPTION_INFORMATION;`
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug)]
pub struct MINIDUMP_EXCEPTION_INFORMATION {
    /// The id of the thread that raised the exception.
    pub ThreadId: u32,
    /// What its exception filter was given.
    pub ExceptionPointers: *mut EXCEPTION_POINTERS,
    /// Whether `ExceptionPointers` is in the dumped process's memory
    /// rather than the writer's: `FALSE` when a process dumps itself.
    pub ClientPointers: BOOL,
}

const _: () = assert!(size_of::<MINIDUMP_EXCEPTION_INFORMATION>() == 16);
const _: () = assert!(align_of::<MINIDUMP_EXCEPTION_INFORMATION>() == 4);
const _: () = assert!(offset_of!(MINIDUMP_EXCEPTION_INFORMATION, ExceptionPointers) == 4);
const _: () = assert!(offset_of!(MINIDUMP_EXCEPTION_INFORMATION, ClientPointers) == 12);

/// A stream that the dump's writer adds to the dump.
/// `minidumpapiset.h`: `typedef struct _MINIDUMP_USER_STREAM { ULONG32
/// Type; ULONG BufferSize; PVOID Buffer; } MINIDUMP_USER_STREAM;`
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug)]
pub struct MINIDUMP_USER_STREAM {
    /// What the stream is, such as [`CommentStreamW`].
    pub Type: u32,
    /// How many bytes of `Buffer` it holds.
    pub BufferSize: u32,
    /// The stream's bytes.
    pub Buffer: *mut c_void,
}

const _: () = assert!(size_of::<MINIDUMP_USER_STREAM>() == 16);
const _: () = assert!(align_of::<MINIDUMP_USER_STREAM>() == 4);
const _: () = assert!(offset_of!(MINIDUMP_USER_STREAM, BufferSize) == 4);
const _: () = assert!(offset_of!(MINIDUMP_USER_STREAM, Buffer) == 8);

/// The streams that the dump's writer adds to the dump.
/// `minidumpapiset.h`: `typedef struct _MINIDUMP_USER_STREAM_INFORMATION {
/// ULONG UserStreamCount; PMINIDUMP_USER_STREAM UserStreamArray; }
/// MINIDUMP_USER_STREAM_INFORMATION;`
#[repr(C, packed(4))]
#[derive(Clone, Copy, Debug)]
pub struct MINIDUMP_USER_STREAM_INFORMATION {
    /// How many streams `UserStreamArray` holds.
    pub UserStreamCount: u32,
    /// The streams.
    pub UserStreamArray: *mut MINIDUMP_USER_STREAM,
}

const _: () = assert!(size_of::<MINIDUMP_USER_STREAM_INFORMATION>() == 12);
const _: () = assert!(align_of::<MINIDUMP_USER_STREAM_INFORMATION>() == 4);
const _: () = assert!(offset_of!(MINIDUMP_USER_STREAM_INFORMATION, UserStreamArray) == 4);

dynlib! {
    /// The functions called in DbgHelp, [`DBGHELP_DLL`].
    ///
    /// DbgHelp is not thread-safe: calls into it from two threads at once
    /// must be taken in turn.
    pub struct DbgHelp: unsafe extern "system" {
        /// Writes a minidump of the process `hProcess`, whose id is
        /// `ProcessId`, into the file `hFile`, holding what `DumpType`
        /// asks, the exception that `ExceptionParam` names if it is not
        /// null, and the streams of `UserStreamParam` if it is not null.
        /// Returns `TRUE`, or `FALSE` on failure, whose reason
        /// `GetLastError` gives as an `HRESULT`. Microsoft advises calling
        /// it from another process where possible, as a process that
        /// crashed may be damaged.
        /// `minidumpapiset.h`: `BOOL WINAPI MiniDumpWriteDump(HANDLE
        /// hProcess, DWORD ProcessId, HANDLE hFile, MINIDUMP_TYPE
        /// DumpType, PMINIDUMP_EXCEPTION_INFORMATION ExceptionParam,
        /// PMINIDUMP_USER_STREAM_INFORMATION UserStreamParam,
        /// PMINIDUMP_CALLBACK_INFORMATION CallbackParam)`
        ///
        /// # Safety
        ///
        /// `hProcess` is a process opened for reading, `hFile` a file open
        /// for writing, and each of the three pointers is null or valid for
        /// the call; `CallbackParam`'s type is not declared here, so it is
        /// null. `ExceptionParam`'s `ExceptionPointers` points to what the
        /// thread `ThreadId` was given, and that thread waits until the call
        /// returns. No other thread is in DbgHelp meanwhile.
        fn MiniDumpWriteDump(
            hProcess: HANDLE,
            ProcessId: u32,
            hFile: HANDLE,
            DumpType: MINIDUMP_TYPE,
            ExceptionParam: *const MINIDUMP_EXCEPTION_INFORMATION,
            UserStreamParam: *const MINIDUMP_USER_STREAM_INFORMATION,
            CallbackParam: *const c_void,
        ) -> BOOL;
    }
}
