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

//! Declarations for Windows: Win32, linked from the system's DLLs.
//!
//! Every function here is in a DLL that Windows 10 has, and is linked at
//! build time through the Windows SDK's import libraries, but XInput's and
//! DbgHelp's, which [`xinput`]'s and [`dbghelp`]'s tables look up while the
//! program runs. The DPI functions need Windows 10 1703, below the engine's
//! floor of 1809.

pub mod avrt;
pub mod dbghelp;
pub mod gdi32;
pub mod kernel32;
pub mod ntdll;
pub mod ole32;
pub mod opengl32;
pub mod shell32;
pub mod types;
pub mod user32;
pub mod wasapi;
pub mod xinput;

#[cfg(test)]
mod tests {
    use core::ptr;

    use super::dbghelp::{DBGHELP_DLL, DbgHelp};
    use super::gdi32::{BLACK_BRUSH, GetStockObject};
    use super::kernel32::{
        GetCurrentProcessId, GetCurrentThreadId, GetModuleHandleW, GetProcAddress,
        LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    use super::ntdll::{OSVERSIONINFOW, RtlGetVersion, STATUS_SUCCESS};
    use super::ole32::CoTaskMemFree;
    use super::shell32::{
        FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
    };
    use super::types::{GUID, PWSTR, S_OK};
    use super::user32::{IDC_ARROW, LoadCursorW};
    use super::xinput::{
        ERROR_BAD_ARGUMENTS, ERROR_DEVICE_NOT_CONNECTED, ERROR_SUCCESS, XINPUT_DLL, XINPUT_DLL_OLD,
        XINPUT_STATE, XInput, XUSER_MAX_COUNT,
    };
    use crate::dynlib::Library;

    /// A DLL from the system's folder, which is never freed.
    struct Loaded(super::types::HMODULE);

    impl Loaded {
        fn system(name: &str) -> Option<Self> {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            // SAFETY: the name ends with a NUL, the file handle is null, and
            // XInput's DLLs are system DLLs, sound to load into any process.
            let module = unsafe {
                LoadLibraryExW(name.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
            };
            (!module.is_null()).then_some(Self(module))
        }
    }

    impl Library for Loaded {
        fn symbol(&self, name: &core::ffi::CStr) -> *const core::ffi::c_void {
            // SAFETY: the module is loaded and never freed, and the name
            // ends with a NUL.
            unsafe { GetProcAddress(self.0, name.as_ptr()) }
        }
    }

    /// Asks the shell for a known folder, and returns its path.
    fn known_folder(id: &GUID) -> String {
        let mut path: PWSTR = ptr::null_mut();
        // SAFETY: `id` is a GUID, a null token means the current user, and
        // `path` is valid for writes.
        let result =
            unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, ptr::null_mut(), &raw mut path) };
        assert_eq!(result, S_OK);
        let mut units = Vec::new();
        for index in 0.. {
            // SAFETY: on success the path ends with a NUL, and this stops at
            // it, so every unit read is inside the string.
            let unit = unsafe { path.wrapping_add(index).read() };
            if unit == 0 {
                break;
            }
            units.push(unit);
        }
        // SAFETY: the shell allocated the string for us, with COM's
        // allocator, and it is not used after this.
        unsafe { CoTaskMemFree(path.cast()) };
        String::from_utf16_lossy(&units)
    }

    #[test]
    fn the_known_folder_ids_name_the_app_data_folders() {
        // What the folders are called is the same in every language of
        // Windows; only Explorer shows translated names.
        let roaming = known_folder(&FOLDERID_RoamingAppData);
        assert!(roaming.ends_with(r"\AppData\Roaming"), "{roaming}");
        let local = known_folder(&FOLDERID_LocalAppData);
        assert!(local.ends_with(r"\AppData\Local"), "{local}");
    }

    #[test]
    fn the_kernel_gives_a_version_of_windows_10_or_later() {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: 0,
            dwMajorVersion: 0,
            dwMinorVersion: 0,
            dwBuildNumber: 0,
            dwPlatformId: 0,
            szCSDVersion: [0; 128],
        };
        version.dwOSVersionInfoSize =
            u32::try_from(size_of::<OSVERSIONINFOW>()).expect("276 bytes fit a u32");
        // SAFETY: `version` is an `OSVERSIONINFOW` that says its own size.
        let status = unsafe { RtlGetVersion(&raw mut version) };
        assert_eq!(status, STATUS_SUCCESS);
        // The engine's floor is Windows 10 1809, build 17763; Windows 11 is
        // 10.0 too.
        assert_eq!((version.dwMajorVersion, version.dwMinorVersion), (10, 0));
        assert!(version.dwBuildNumber >= 17763, "{}", version.dwBuildNumber);
        // `VER_PLATFORM_WIN32_NT`.
        assert_eq!(version.dwPlatformId, 2);
    }

    #[test]
    fn the_system_has_the_program_the_arrow_and_the_black_brush() {
        // SAFETY: a null name asks for the program itself.
        let program = unsafe { GetModuleHandleW(ptr::null()) };
        assert!(!program.is_null());
        // SAFETY: `IDC_ARROW` is a standard pointer shape, which needs no
        // module.
        let arrow = unsafe { LoadCursorW(ptr::null_mut(), IDC_ARROW) };
        assert!(!arrow.is_null());
        assert!(!GetStockObject(BLACK_BRUSH).is_null());
    }

    #[test]
    fn both_xinputs_have_the_table_and_read_every_slot_or_say_it_is_empty() {
        for name in [XINPUT_DLL, XINPUT_DLL_OLD] {
            let library = Loaded::system(name).unwrap_or_else(|| panic!("{name} loads"));
            // SAFETY: the library is XInput, which the table was written
            // for, and it is never freed.
            let xinput = unsafe { XInput::load(&library) }.expect("XInput has its function");
            let mut state = XINPUT_STATE::default();
            for slot in 0..XUSER_MAX_COUNT {
                let result = (xinput.XInputGetState)(slot, &mut state);
                assert!(
                    result == ERROR_SUCCESS || result == ERROR_DEVICE_NOT_CONNECTED,
                    "{name}, slot {slot}: {result}"
                );
            }
            assert_eq!(
                (xinput.XInputGetState)(XUSER_MAX_COUNT, &mut state),
                ERROR_BAD_ARGUMENTS,
                "{name}"
            );
        }
    }

    #[test]
    fn dbghelp_has_its_table() {
        let library = Loaded::system(DBGHELP_DLL).expect("DbgHelp loads");
        // SAFETY: the library is DbgHelp, which the table was written for,
        // and it is never freed.
        if let Err(missing) = unsafe { DbgHelp::load(&library) } {
            panic!("DbgHelp lacks its function: {missing}");
        }
    }

    #[test]
    fn the_process_and_the_thread_have_ids() {
        assert_eq!(GetCurrentProcessId(), std::process::id());
        let here = GetCurrentThreadId();
        let there = std::thread::spawn(|| GetCurrentThreadId())
            .join()
            .expect("the thread ran");
        assert_ne!(here, 0);
        assert_ne!(here, there);
    }

    #[test]
    fn a_dll_that_is_not_in_the_system_s_folder_does_not_load_from_it() {
        assert!(Loaded::system("nadir-no-such-library.dll").is_none());
    }
}
