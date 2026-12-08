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

//! What system the game runs on, and where its program is in memory, for
//! crash reports and logs.

#[cfg(target_os = "linux")]
use crate::linux::os_description as system_description;
#[cfg(target_os = "linux")]
use crate::linux::program_load_address as load_address;
#[cfg(target_os = "windows")]
use crate::windows::os_description as system_description;
#[cfg(target_os = "windows")]
use crate::windows::program_load_address as load_address;

/// Describes the operating system the game runs on and the processor's
/// architecture, in one line, for crash reports and logs.
///
/// - On Linux: the distribution's name from `os-release`, the kernel's
///   version and the architecture, such as
///   `Ubuntu 24.04.1 LTS (Linux 6.8.0-49-generic, x86_64)`. A part that
///   cannot be read is left out, or said to be unknown.
/// - On Windows: Windows 10 or 11, the version the kernel gives and the
///   architecture, such as `Windows 11 (10.0.26100, x86_64)`. Windows 11
///   calls itself 10.0 too, and is told apart by its build, 22000 or later.
/// - On macOS: the system's name and the architecture only, as
///   `macOS (aarch64)`, until roadmap M1.6 reads its version.
///
/// On Linux it reads two small files, so call it once, not every frame.
pub fn os_description() -> String {
    system_description()
}

/// Returns the running program's load address: the address in memory where
/// the first byte of its file is mapped.
///
/// A crash report gives it beside the backtrace's addresses. An address less
/// the load address is an offset into the program's file, which a tool can
/// look up in the program's symbols (`docs/05-release.md`,
/// "Symbolication"). The load address changes at every launch, because the
/// system loads programs at random addresses (address space layout
/// randomization, ASLR).
///
/// - On Linux it reads the process's mappings, `/proc/self/maps`. The
///   file is the one that holds the engine's code: the game's program, or
///   the shared library the engine is linked into.
/// - On Windows it is the program's module handle (`GetModuleHandleW` of
///   no name), which is the address where Windows loaded the program's
///   `.exe`.
/// - On macOS it returns `None` for now: roadmap task M1.6 reads it there.
///
/// It also returns `None` where the system does not say. On Linux it reads
/// a file, so call it once, not every frame.
pub fn program_load_address() -> Option<usize> {
    load_address()
}

/// No load address: macOS does not read one yet.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn load_address() -> Option<usize> {
    None
}

/// The system's name and the architecture: what every system can say.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn system_description() -> String {
    use std::env::consts::{ARCH, OS};

    format!("{} ({ARCH})", system_name(OS))
}

/// The name of `os`, one of [`std::env::consts::OS`]'s values, as people
/// write it.
#[cfg(any(test, not(any(target_os = "linux", target_os = "windows"))))]
fn system_name(os: &str) -> &str {
    match os {
        "linux" => "Linux",
        "macos" => "macOS",
        "windows" => "Windows",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::env::consts::{ARCH, OS};

    use super::*;

    #[test]
    fn systems_are_named_as_people_write_them() {
        assert_eq!(system_name("linux"), "Linux");
        assert_eq!(system_name("macos"), "macOS");
        assert_eq!(system_name("windows"), "Windows");
        assert_eq!(system_name("freebsd"), "freebsd");
    }

    #[test]
    fn the_description_names_the_system_and_the_architecture() {
        let description = os_description();
        assert!(description.contains(system_name(OS)), "{description}");
        assert!(description.ends_with(&format!("{ARCH})")), "{description}");
        assert!(!description.contains('\n'), "{description}");
    }

    /// Linux and Windows read the load address, and macOS does not yet
    /// (roadmap M1.6). The program's code is above it.
    #[test]
    fn linux_and_windows_give_a_load_address_so_far() {
        let loaded = program_load_address();
        assert_eq!(loaded.is_some(), OS == "linux" || OS == "windows");
        if let Some(start) = loaded {
            let code = (program_load_address as fn() -> Option<usize>) as usize;
            assert!(start <= code, "{start:#x} is above the code at {code:#x}");
        }
    }
}
