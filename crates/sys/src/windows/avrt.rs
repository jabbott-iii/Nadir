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

//! The Multimedia Class Scheduler Service (MMCSS), which raises the priority
//! of a thread that plays audio, so that other work does not delay it
//! (`avrt.dll`).
//!
//! Source: `avrt.h` of the Windows SDK.

// The functions and parameters keep the names their headers give them, so
// that each one can be compared with its header.
#![allow(non_snake_case)]

use super::types::{BOOL, HANDLE, LPCWSTR};

#[link(name = "avrt")]
unsafe extern "system" {
    /// Puts this thread in the MMCSS task `TaskName`, such as `Pro Audio`,
    /// and returns the handle that takes it out again, or null on failure.
    /// `*TaskIndex` is 0 on the first call. `avrt.h`: `HANDLE
    /// AvSetMmThreadCharacteristicsW(LPCWSTR TaskName, LPDWORD TaskIndex)`
    ///
    /// # Safety
    ///
    /// `TaskName` ends with a NUL, and `TaskIndex` is valid for reads and
    /// writes.
    pub fn AvSetMmThreadCharacteristicsW(TaskName: LPCWSTR, TaskIndex: *mut u32) -> HANDLE;

    /// Takes this thread out of its MMCSS task, and frees the handle.
    /// `avrt.h`: `BOOL AvRevertMmThreadCharacteristics(HANDLE AvrtHandle)`
    ///
    /// # Safety
    ///
    /// `AvrtHandle` came from [`AvSetMmThreadCharacteristicsW`] on this
    /// thread, and is not freed yet.
    pub fn AvRevertMmThreadCharacteristics(AvrtHandle: HANDLE) -> BOOL;
}
