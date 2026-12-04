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

//! The core of the system: modules and the functions they export, events,
//! waits and handles (`kernel32.dll`).
//!
//! Sources: `libloaderapi.h`, `synchapi.h`, `handleapi.h`, `winbase.h` and
//! `winerror.h` of the Windows SDK. Errors are read with
//! `std::io::Error::last_os_error`, which calls `GetLastError`, so that is
//! not declared here.

// The functions and parameters keep the names their headers give them, so
// that each one can be compared with its header.
#![allow(non_snake_case)]

use core::ffi::c_void;

use super::types::{BOOL, FARPROC, HANDLE, HMODULE, LPCSTR, LPCWSTR};

/// [`WaitForSingleObject`]'s result when the object was signaled.
/// `winbase.h`: `#define WAIT_OBJECT_0 ((STATUS_WAIT_0 ) + 0 )`, where
/// `winnt.h` has `#define STATUS_WAIT_0 ((DWORD )0x00000000L)`.
pub const WAIT_OBJECT_0: u32 = 0;

/// [`WaitForSingleObject`]'s result when the time ran out first.
/// `winerror.h`: `#define WAIT_TIMEOUT 258L`
pub const WAIT_TIMEOUT: u32 = 258;

/// [`LoadLibraryExW`]'s flag that looks for the DLL in the system's own
/// folder (`System32`) alone, so that a DLL of the same name beside the
/// program, or in the folder it runs in, is never loaded in its place.
/// `libloaderapi.h`: `#define LOAD_LIBRARY_SEARCH_SYSTEM32 0x00000800`
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

#[link(name = "kernel32")]
unsafe extern "system" {
    /// Makes an event, signaled or not as `bInitialState` says, that resets
    /// itself after one waiter wakes unless `bManualReset`. Returns its
    /// handle, which [`CloseHandle`] frees, or null on failure.
    /// `synchapi.h`: `HANDLE CreateEventW(LPSECURITY_ATTRIBUTES
    /// lpEventAttributes, BOOL bManualReset, BOOL bInitialState, LPCWSTR
    /// lpName)`
    ///
    /// # Safety
    ///
    /// `lpEventAttributes` is null or a valid `SECURITY_ATTRIBUTES`, which
    /// is not declared here, and `lpName` is null or ends with a NUL.
    pub fn CreateEventW(
        lpEventAttributes: *mut c_void,
        bManualReset: BOOL,
        bInitialState: BOOL,
        lpName: LPCWSTR,
    ) -> HANDLE;

    /// Waits up to `dwMilliseconds` for the object to be signaled. Returns
    /// [`WAIT_OBJECT_0`], [`WAIT_TIMEOUT`], or `WAIT_FAILED` (`u32::MAX`),
    /// whose reason `GetLastError` gives. A handle that is not open is a
    /// failure, not undefined behavior, so it is safe.
    /// `synchapi.h`: `DWORD WaitForSingleObject(HANDLE hHandle, DWORD
    /// dwMilliseconds)`
    pub safe fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: u32) -> u32;

    /// Closes a handle, such as an event's. `handleapi.h`: `BOOL
    /// CloseHandle(HANDLE hObject)`
    ///
    /// # Safety
    ///
    /// `hObject` is open, the caller owns it, and nothing uses it after.
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;

    /// Returns the handle of a module that this process has loaded, or of
    /// the program itself for a null name. Returns null on failure. The
    /// handle is not counted: nothing frees it.
    /// `libloaderapi.h`: `HMODULE GetModuleHandleW(LPCWSTR lpModuleName)`
    ///
    /// # Safety
    ///
    /// `lpModuleName` is null or ends with a NUL.
    pub fn GetModuleHandleW(lpModuleName: LPCWSTR) -> HMODULE;

    /// Returns the address of the function called `lpProcName` that a
    /// module exports, or null if it has none. Errors are read with
    /// `GetLastError`.
    /// `libloaderapi.h`: `FARPROC GetProcAddress(HMODULE hModule, LPCSTR
    /// lpProcName)`
    ///
    /// # Safety
    ///
    /// `hModule` is a module that this process has loaded, and
    /// `lpProcName` ends with a NUL. The address is of the module, and
    /// stays valid only while the module is loaded.
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: LPCSTR) -> FARPROC;

    /// Loads a DLL into the process, or finds it if it is loaded already,
    /// and returns its handle, or null on failure, whose reason
    /// `GetLastError` gives. Each load is counted, and only `FreeLibrary`,
    /// which is not declared here, takes one back: a DLL loaded through
    /// this stays loaded until the process exits.
    /// `libloaderapi.h`: `HMODULE LoadLibraryExW(LPCWSTR lpLibFileName,
    /// HANDLE hFile, DWORD dwFlags)`
    ///
    /// # Safety
    ///
    /// `lpLibFileName` ends with a NUL, `hFile` is null, and the DLL is
    /// sound to load into this process, as its initialization runs in it.
    pub fn LoadLibraryExW(lpLibFileName: LPCWSTR, hFile: HANDLE, dwFlags: u32) -> HMODULE;
}
