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

//! The system's version, as the kernel gives it (`ntdll.dll`).
//!
//! `GetVersionExW` in `kernel32.dll` is not used: it gives the version that
//! the program's manifest says it was tested on, not the system's, and is
//! deprecated. `RtlGetVersion` gives the system's own.
//!
//! Sources: `winnt.h` and `ntstatus.h` of the Windows SDK; `RtlGetVersion`
//! is declared in the Windows Driver Kit's `wdm.h`, and documented on
//! Microsoft Learn ("RtlGetVersion function (wdm.h)"). The SDK has the
//! import library, `ntdll.lib`.

// The types, functions and fields keep the names their headers give them
// (`OSVERSIONINFOW`, `dwBuildNumber`), so that each one can be compared with
// its header.
#![allow(non_camel_case_types, non_snake_case)]

use core::mem::offset_of;

/// The result of a call into the kernel: negative for an error.
/// `bcrypt.h`: `typedef LONG NTSTATUS;` (`LONG` is 4 bytes on Windows.)
pub type NTSTATUS = i32;

/// `ntstatus.h`: `#define STATUS_SUCCESS ((NTSTATUS)0x00000000L)`
pub const STATUS_SUCCESS: NTSTATUS = 0x0000_0000;

/// The system's version. Windows 10 and 11 are both 10.0; Windows 11's
/// builds are 22000 and later.
/// `winnt.h`: `typedef struct _OSVERSIONINFOW { DWORD dwOSVersionInfoSize;
/// DWORD dwMajorVersion; DWORD dwMinorVersion; DWORD dwBuildNumber; DWORD
/// dwPlatformId; WCHAR szCSDVersion[ 128 ]; } OSVERSIONINFOW, ...,
/// RTL_OSVERSIONINFOW, *PRTL_OSVERSIONINFOW;`
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OSVERSIONINFOW {
    /// The size of this struct in bytes, which the caller sets.
    pub dwOSVersionInfoSize: u32,
    /// The major version: 10 for Windows 10 and 11.
    pub dwMajorVersion: u32,
    /// The minor version: 0 for Windows 10 and 11.
    pub dwMinorVersion: u32,
    /// The build number, such as 19045 or 26100.
    pub dwBuildNumber: u32,
    /// The platform: 2 (`VER_PLATFORM_WIN32_NT`) on every supported system.
    pub dwPlatformId: u32,
    /// The latest service pack, in UTF-16 ending with a NUL; empty since
    /// Windows 10.
    pub szCSDVersion: [u16; 128],
}

// Five `DWORD`s of 4 bytes, then 128 `WCHAR`s of 2: 276 bytes, aligned to 4,
// on every Windows target.
const _: () = assert!(size_of::<OSVERSIONINFOW>() == 276);
const _: () = assert!(align_of::<OSVERSIONINFOW>() == 4);
const _: () = assert!(offset_of!(OSVERSIONINFOW, dwBuildNumber) == 12);
const _: () = assert!(offset_of!(OSVERSIONINFOW, szCSDVersion) == 20);

#[link(name = "ntdll")]
unsafe extern "system" {
    /// Fills `lpVersionInformation` with the system's version, and returns
    /// [`STATUS_SUCCESS`]. Callable from a program as well as from a
    /// driver.
    /// `wdm.h`: `NTSYSAPI NTSTATUS RtlGetVersion(PRTL_OSVERSIONINFOW
    /// lpVersionInformation);`
    ///
    /// # Safety
    ///
    /// `lpVersionInformation` is valid for reads and writes of an
    /// [`OSVERSIONINFOW`], whose `dwOSVersionInfoSize` is its size.
    pub fn RtlGetVersion(lpVersionInformation: *mut OSVERSIONINFOW) -> NTSTATUS;
}
