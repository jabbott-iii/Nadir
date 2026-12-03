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

//! POSIX threads, as macOS extends them, from `libSystem`.
//!
//! Source: `pthread.h` of the macOS SDK, and Apple's manual page
//! `pthread_main_np(3)`. Only what the platform calls is declared. The
//! declaration is from Apple's documentation, and needs verifying on macOS:
//! this session had no SDK headers.

use core::ffi::c_int;

// Every macOS program links `libSystem`, Rust's standard library included,
// so this block names no library.
unsafe extern "C" {
    /// Returns 1 on the process's main thread, the one that ran `main`, and
    /// 0 on any other. `_np` marks it as not portable: POSIX has no such
    /// function. `pthread.h`: `int pthread_main_np(void);`
    ///
    /// Safe: it takes nothing, and only asks which thread calls it.
    pub safe fn pthread_main_np() -> c_int;
}
