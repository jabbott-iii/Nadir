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

//! COM's memory allocator, starting and ending COM on a thread, and making
//! its objects (`ole32.dll`).
//!
//! Sources: `combaseapi.h` and `objbase.h` of the Windows SDK.

// The functions keep the names their headers give them, so that each one can
// be compared with its header.
#![allow(non_snake_case)]

use core::ffi::c_void;

use super::types::{GUID, HRESULT};

/// For [`CoInitializeEx`]: the thread is in the multithreaded apartment,
/// whose objects any of its threads may call, as an audio thread's are.
/// `combaseapi.h`: `COINITBASE_MULTITHREADED = 0x0,`, which `objbase.h`
/// gives as `COINIT_MULTITHREADED`.
pub const COINIT_MULTITHREADED: u32 = 0x0;

/// For [`CoCreateInstance`]: the object may be in this process, in a
/// handler, or in another process on this or another machine.
/// `combaseapi.h`: `#define CLSCTX_ALL (CLSCTX_INPROC_SERVER|
/// CLSCTX_INPROC_HANDLER| CLSCTX_LOCAL_SERVER| CLSCTX_REMOTE_SERVER)`,
/// which `wtypesbase.h` gives as `0x1`, `0x2`, `0x4` and `0x10`.
pub const CLSCTX_ALL: u32 = 0x17;

/// For [`CoInitializeEx`]: the thread is a single-threaded apartment, whose
/// objects only it calls, as the shell's are. `objbase.h`:
/// `COINIT_APARTMENTTHREADED = 0x2,` (in `enum tagCOINIT`)
pub const COINIT_APARTMENTTHREADED: u32 = 0x2;

/// For [`CoInitializeEx`]: COM leaves out OLE 1's support through DDE, as
/// Microsoft advises before `ShellExecuteW`. `objbase.h`:
/// `COINIT_DISABLE_OLE1DDE = 0x4,` (in `enum tagCOINIT`)
pub const COINIT_DISABLE_OLE1DDE: u32 = 0x4;

#[link(name = "ole32")]
unsafe extern "system" {
    /// Frees memory that COM, or a function such as `SHGetKnownFolderPath`,
    /// allocated for the caller. A null pointer is allowed, and does nothing.
    /// `combaseapi.h`: `void CoTaskMemFree(LPVOID pv)`
    ///
    /// # Safety
    ///
    /// `pv` is null, or came from COM's allocator and is not freed yet.
    pub fn CoTaskMemFree(pv: *mut c_void);

    /// Starts COM on this thread, in the model `dwCoInit` names. Returns
    /// `S_OK`, or `S_FALSE` if COM was started on this thread already in the
    /// same model; either one is to be balanced by a [`CoUninitialize`].
    /// Returns `RPC_E_CHANGED_MODE` if it was started in another model,
    /// which needs no `CoUninitialize`, and another negative [`HRESULT`] on
    /// any other failure.
    /// `combaseapi.h`: `HRESULT CoInitializeEx(LPVOID pvReserved, DWORD
    /// dwCoInit)`
    ///
    /// # Safety
    ///
    /// `pvReserved` is null.
    pub fn CoInitializeEx(pvReserved: *mut c_void, dwCoInit: u32) -> HRESULT;

    /// Ends COM on this thread, once for each [`CoInitializeEx`] that
    /// succeeded on it. The last one frees what COM holds for the thread.
    /// `combaseapi.h`: `void CoUninitialize(void)`
    ///
    /// # Safety
    ///
    /// A `CoInitializeEx` on this thread succeeded, this call balances it,
    /// and nothing on the thread uses COM through it any more.
    pub fn CoUninitialize();

    /// Makes an object of the class `rclsid`, and gives its interface
    /// `riid` in `*ppv`, which the caller releases.
    /// `combaseapi.h`: `HRESULT CoCreateInstance(REFCLSID rclsid, LPUNKNOWN
    /// pUnkOuter, DWORD dwClsContext, REFIID riid, LPVOID *ppv)`
    ///
    /// # Safety
    ///
    /// COM is started on this thread; `rclsid` and `riid` point to GUIDs;
    /// `pUnkOuter` is null, or an object that aggregates the new one;
    /// `ppv` is valid for a write, and `riid` names the interface whose
    /// pointer the caller reads from it.
    pub fn CoCreateInstance(
        rclsid: *const GUID,
        pUnkOuter: *mut c_void,
        dwClsContext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> HRESULT;
}
