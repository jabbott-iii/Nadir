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

//! The Windows backend: a Win32 window and its OpenGL context, audio output
//! through WASAPI, gamepads through XInput, the user's folders, message
//! boxes, the system's version, where the program is in memory, and crash
//! dumps.

mod dumps;
mod input;
mod keymap;
mod paths;
pub(crate) mod wasapi;
mod wgl;
mod window;
mod xinput;

use core::marker::PhantomData;
use core::ptr;
use std::env::consts::ARCH;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use nadir_core::log::warn;
use nadir_sys::windows::kernel32::GetModuleHandleW;
use nadir_sys::windows::ntdll::{OSVERSIONINFOW, RtlGetVersion, STATUS_SUCCESS};
use nadir_sys::windows::ole32::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use nadir_sys::windows::shell32::ShellExecuteW;
use nadir_sys::windows::types::RPC_E_CHANGED_MODE;
use nadir_sys::windows::user32::{
    IDYES, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_YESNO, MessageBoxW, SW_SHOWNORMAL,
};

pub(crate) use dumps::{Dump, set_crash_dump_handler};
pub(crate) use paths::user_dirs;
pub(crate) use wgl::Headless;
pub(crate) use window::Backend;
pub(crate) use xinput::Gamepads;

/// The first build of Windows 11, which calls itself 10.0 as Windows 10
/// does.
const FIRST_WINDOWS_11_BUILD: u32 = 22000;

/// `text` in UTF-16, ending with a NUL, for Windows. A NUL inside `text`
/// ends the string there, as far as Windows can see.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// Shows an error in a message box, and waits until the player closes it.
pub(crate) fn message_box(title: &str, message: &str) {
    // A failure has nowhere to be reported but where the message also went:
    // stderr, written before this.
    let _ = show_box(title, message, MB_OK | MB_ICONERROR);
}

/// Shows an error in a message box that asks whether to open `folder`, and
/// waits until the player answers. Yes opens the folder in File Explorer.
pub(crate) fn message_box_with_folder(title: &str, message: &str, folder: &Path) {
    let question = format!("{message}\n\nOpen {}?", folder.display());
    if show_box(title, &question, MB_YESNO | MB_ICONWARNING) == IDYES {
        open_folder(folder);
    }
}

/// Shows a message box of the buttons and icon `style` names, with no owner
/// window, and returns the button chosen, or 0 if it failed.
fn show_box(title: &str, message: &str, style: u32) -> i32 {
    // A box can come before the game's window, as the crash notice of the
    // next launch does: the process's DPI awareness must be set first.
    window::become_dpi_aware();
    let (title, message) = (wide(title), wide(message));
    // SAFETY: both strings end with a NUL, and a box with no owner window is
    // allowed.
    unsafe { MessageBoxW(ptr::null_mut(), message.as_ptr(), title.as_ptr(), style) }
}

/// Opens `folder` in File Explorer, and logs a failure.
fn open_folder(folder: &Path) {
    let path: Vec<u16> = folder.as_os_str().encode_wide().chain([0]).collect();
    // The shell's extensions may need COM on this thread (Microsoft's
    // advice for `ShellExecuteW`).
    let _com = Apartment::start();
    // SAFETY: the path ends with a NUL, and every other string is null. With
    // no operation, the shell does a folder's default: it opens it.
    let opened = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            ptr::null(),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL.cast_signed(),
        )
    };
    // Not a module: a number above 32 for success, or else an error code.
    let code = opened.addr();
    if code <= 32 {
        warn!(
            "could not open {} in File Explorer: ShellExecuteW failed with {code}",
            folder.display()
        );
    }
}

/// COM, started on this thread as a single-threaded apartment for as long
/// as this lives, unless it ran here in the other model already.
struct Apartment {
    /// Whether [`CoInitializeEx`] succeeded, and so must be balanced.
    started: bool,
    /// Keeps the apartment on the thread that started it: neither `Send`
    /// nor `Sync`, so it is dropped there.
    _thread: PhantomData<*const ()>,
}

impl Apartment {
    /// Starts COM on this thread, or finds that it runs here already.
    fn start() -> Self {
        // SAFETY: the reserved pointer is null.
        let result = unsafe {
            CoInitializeEx(
                ptr::null_mut(),
                COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE,
            )
        };
        // `S_OK` and `S_FALSE` both count, and both need a
        // `CoUninitialize`. COM running in the other model serves too.
        if result < 0 && result != RPC_E_CHANGED_MODE {
            warn!("COM did not start on this thread: CoInitializeEx failed with {result:#010x}");
        }
        Self {
            started: result >= 0,
            _thread: PhantomData,
        }
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.started {
            // SAFETY: `start`'s `CoInitializeEx` succeeded on this thread,
            // which an `Apartment` never leaves, this balances it, and the
            // call that needed COM has returned.
            unsafe { CoUninitialize() };
        }
    }
}

/// The system's name, version and architecture, as
/// `Windows 11 (10.0.26100, x86_64)`, or without the version if the kernel
/// will not give it.
pub(crate) fn os_description() -> String {
    describe(version(), ARCH)
}

/// Where the program's file starts in memory: its module's handle, which is
/// that address ([`crate::program_load_address`]).
pub(crate) fn program_load_address() -> Option<usize> {
    // SAFETY: a null name asks for the program's own module, and is no
    // string to read.
    let module = unsafe { GetModuleHandleW(ptr::null()) };
    (!module.is_null()).then(|| module.addr())
}

/// The system's version, as major, minor and build, or `None` if the kernel
/// will not give it.
fn version() -> Option<(u32, u32, u32)> {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: 0,
        dwMajorVersion: 0,
        dwMinorVersion: 0,
        dwBuildNumber: 0,
        dwPlatformId: 0,
        szCSDVersion: [0; 128],
    };
    info.dwOSVersionInfoSize =
        u32::try_from(size_of::<OSVERSIONINFOW>()).expect("the struct is 276 bytes");
    // SAFETY: `info` is an `OSVERSIONINFOW` that says its own size.
    let status = unsafe { RtlGetVersion(&raw mut info) };
    (status == STATUS_SUCCESS).then_some((
        info.dwMajorVersion,
        info.dwMinorVersion,
        info.dwBuildNumber,
    ))
}

/// What [`os_description`] says of `version`, as major, minor and build, on
/// the architecture `arch`.
fn describe(version: Option<(u32, u32, u32)>, arch: &str) -> String {
    match version {
        Some((10, 0, build)) if build >= FIRST_WINDOWS_11_BUILD => {
            format!("Windows 11 (10.0.{build}, {arch})")
        }
        Some((10, 0, build)) => format!("Windows 10 (10.0.{build}, {arch})"),
        Some((major, minor, build)) => format!("Windows ({major}.{minor}.{build}, {arch})"),
        None => format!("Windows ({arch})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_string_is_utf_16_with_a_nul_at_the_end() {
        assert_eq!(wide(""), [0]);
        assert_eq!(wide("Nadir"), [0x4E, 0x61, 0x64, 0x69, 0x72, 0]);
        assert_eq!(wide("é"), [0xE9, 0]);
        // Outside the basic plane: a surrogate pair.
        assert_eq!(wide("\u{1F3AE}"), [0xD83C, 0xDFAE, 0]);
    }

    #[test]
    fn windows_11_is_told_from_windows_10_by_its_build() {
        assert_eq!(
            describe(Some((10, 0, 26100)), "x86_64"),
            "Windows 11 (10.0.26100, x86_64)"
        );
        assert_eq!(
            describe(Some((10, 0, 22000)), "aarch64"),
            "Windows 11 (10.0.22000, aarch64)"
        );
        assert_eq!(
            describe(Some((10, 0, 21999)), "x86_64"),
            "Windows 10 (10.0.21999, x86_64)"
        );
        assert_eq!(
            describe(Some((10, 0, 17763)), "x86_64"),
            "Windows 10 (10.0.17763, x86_64)"
        );
    }

    #[test]
    fn another_version_is_given_as_numbers_and_none_is_left_out() {
        assert_eq!(
            describe(Some((6, 3, 9600)), "x86_64"),
            "Windows (6.3.9600, x86_64)"
        );
        assert_eq!(
            describe(Some((11, 0, 30000)), "x86_64"),
            "Windows (11.0.30000, x86_64)"
        );
        assert_eq!(describe(None, "x86_64"), "Windows (x86_64)");
    }

    #[test]
    fn this_system_is_windows_10_or_11_with_its_build() {
        let (major, minor, build) = version().expect("the kernel gives its version");
        assert_eq!((major, minor), (10, 0));
        let description = os_description();
        let name = if build >= FIRST_WINDOWS_11_BUILD {
            "Windows 11"
        } else {
            "Windows 10"
        };
        assert_eq!(description, format!("{name} (10.0.{build}, {ARCH})"));
    }

    #[test]
    fn com_starts_and_ends_on_a_thread_and_twice_is_balanced() {
        std::thread::spawn(|| {
            let first = Apartment::start();
            assert!(first.started);
            // `S_FALSE`: COM runs here already, and this one is counted too.
            let second = Apartment::start();
            assert!(second.started);
        })
        .join()
        .expect("the thread did not panic");
    }
}
