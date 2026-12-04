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

//! XInput, which reads Xbox controllers and the controllers that act as
//! one, in four slots, each a player's.
//!
//! It is not linked. `nadir-platform` loads [`XINPUT_DLL`], or
//! [`XINPUT_DLL_OLD`] where that fails, while the program runs, and looks
//! its function up through the [`XInput`] table, so that a machine without
//! it plays on, without gamepads.
//!
//! Sources: `Xinput.h` and `winerror.h` of the Windows SDK 10.0.26100.0,
//! checked against it by a C program on 2026-12-04.

// The types, fields and parameters keep the names their headers give them,
// so that each one can be compared with its header.
#![allow(non_snake_case)]

use core::mem::offset_of;

use crate::dynlib::dynlib;

/// The XInput of Windows 8 and later. `Xinput.h`: `#define XINPUT_DLL_W
/// L"xinput1_4.dll"`, where `_WIN32_WINNT >= _WIN32_WINNT_WIN8`.
pub const XINPUT_DLL: &str = "xinput1_4.dll";

/// The XInput that Windows has had since Vista, for where [`XINPUT_DLL`]
/// cannot be loaded. `Xinput.h`: `#define XINPUT_DLL_W L"xinput9_1_0.dll"`,
/// for older targets.
pub const XINPUT_DLL_OLD: &str = "xinput9_1_0.dll";

/// The slots, numbered from 0. `Xinput.h`: `#define XUSER_MAX_COUNT 4`
pub const XUSER_MAX_COUNT: u32 = 4;

/// [`XINPUT_GAMEPAD::wButtons`]'s bit for the d-pad's up.
/// `Xinput.h`: `#define XINPUT_GAMEPAD_DPAD_UP 0x0001`
pub const XINPUT_GAMEPAD_DPAD_UP: u16 = 0x0001;
/// The d-pad's down. `Xinput.h`: `#define XINPUT_GAMEPAD_DPAD_DOWN 0x0002`
pub const XINPUT_GAMEPAD_DPAD_DOWN: u16 = 0x0002;
/// The d-pad's left. `Xinput.h`: `#define XINPUT_GAMEPAD_DPAD_LEFT 0x0004`
pub const XINPUT_GAMEPAD_DPAD_LEFT: u16 = 0x0004;
/// The d-pad's right. `Xinput.h`: `#define XINPUT_GAMEPAD_DPAD_RIGHT
/// 0x0008`
pub const XINPUT_GAMEPAD_DPAD_RIGHT: u16 = 0x0008;
/// Start, or Menu. `Xinput.h`: `#define XINPUT_GAMEPAD_START 0x0010`
pub const XINPUT_GAMEPAD_START: u16 = 0x0010;
/// Back, or View. `Xinput.h`: `#define XINPUT_GAMEPAD_BACK 0x0020`
pub const XINPUT_GAMEPAD_BACK: u16 = 0x0020;
/// The left stick, pressed in. `Xinput.h`: `#define
/// XINPUT_GAMEPAD_LEFT_THUMB 0x0040`
pub const XINPUT_GAMEPAD_LEFT_THUMB: u16 = 0x0040;
/// The right stick, pressed in. `Xinput.h`: `#define
/// XINPUT_GAMEPAD_RIGHT_THUMB 0x0080`
pub const XINPUT_GAMEPAD_RIGHT_THUMB: u16 = 0x0080;
/// The left bumper. `Xinput.h`: `#define XINPUT_GAMEPAD_LEFT_SHOULDER
/// 0x0100`
pub const XINPUT_GAMEPAD_LEFT_SHOULDER: u16 = 0x0100;
/// The right bumper. `Xinput.h`: `#define XINPUT_GAMEPAD_RIGHT_SHOULDER
/// 0x0200`
pub const XINPUT_GAMEPAD_RIGHT_SHOULDER: u16 = 0x0200;
/// A, the bottom face button. `Xinput.h`: `#define XINPUT_GAMEPAD_A
/// 0x1000`
pub const XINPUT_GAMEPAD_A: u16 = 0x1000;
/// B, the right face button. `Xinput.h`: `#define XINPUT_GAMEPAD_B
/// 0x2000`
pub const XINPUT_GAMEPAD_B: u16 = 0x2000;
/// X, the left face button. `Xinput.h`: `#define XINPUT_GAMEPAD_X
/// 0x4000`
pub const XINPUT_GAMEPAD_X: u16 = 0x4000;
/// Y, the top face button. `Xinput.h`: `#define XINPUT_GAMEPAD_Y
/// 0x8000`
pub const XINPUT_GAMEPAD_Y: u16 = 0x8000;

/// [`XInput::XInputGetState`]'s result when it read the slot.
/// `winerror.h`: `#define ERROR_SUCCESS 0L`
pub const ERROR_SUCCESS: u32 = 0;

/// [`XInput::XInputGetState`]'s result for a slot past the last.
/// `winerror.h`: `#define ERROR_BAD_ARGUMENTS 160L`
pub const ERROR_BAD_ARGUMENTS: u32 = 160;

/// [`XInput::XInputGetState`]'s result for a slot with no controller.
/// `winerror.h`: `#define ERROR_DEVICE_NOT_CONNECTED 1167L`
pub const ERROR_DEVICE_NOT_CONNECTED: u32 = 1167;

/// What a controller's buttons, triggers and sticks are now.
/// `Xinput.h`: `typedef struct _XINPUT_GAMEPAD { WORD wButtons; BYTE
/// bLeftTrigger; BYTE bRightTrigger; SHORT sThumbLX; SHORT sThumbLY; SHORT
/// sThumbRX; SHORT sThumbRY; } XINPUT_GAMEPAD;`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XINPUT_GAMEPAD {
    /// A bit for each button that is down: the `XINPUT_GAMEPAD_*`
    /// constants.
    pub wButtons: u16,
    /// The left trigger, from 0 (let go) to 255.
    pub bLeftTrigger: u8,
    /// The right trigger, from 0 (let go) to 255.
    pub bRightTrigger: u8,
    /// The left stick's x, from -32768 (left) to 32767 (right).
    pub sThumbLX: i16,
    /// The left stick's y, from -32768 (down) to 32767 (up).
    pub sThumbLY: i16,
    /// The right stick's x, as the left's.
    pub sThumbRX: i16,
    /// The right stick's y, as the left's: positive up.
    pub sThumbRY: i16,
}

const _: () = assert!(size_of::<XINPUT_GAMEPAD>() == 12);
const _: () = assert!(align_of::<XINPUT_GAMEPAD>() == 2);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, bLeftTrigger) == 2);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, bRightTrigger) == 3);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, sThumbLX) == 4);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, sThumbLY) == 6);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, sThumbRX) == 8);
const _: () = assert!(offset_of!(XINPUT_GAMEPAD, sThumbRY) == 10);

/// A controller's state, as [`XInput::XInputGetState`] reads it.
/// `Xinput.h`: `typedef struct _XINPUT_STATE { DWORD dwPacketNumber;
/// XINPUT_GAMEPAD Gamepad; } XINPUT_STATE;`
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XINPUT_STATE {
    /// A number that changes whenever the state does.
    pub dwPacketNumber: u32,
    /// The state.
    pub Gamepad: XINPUT_GAMEPAD,
}

const _: () = assert!(size_of::<XINPUT_STATE>() == 16);
const _: () = assert!(align_of::<XINPUT_STATE>() == 4);
const _: () = assert!(offset_of!(XINPUT_STATE, Gamepad) == 4);

dynlib! {
    /// The functions called in XInput, [`XINPUT_DLL`] or
    /// [`XINPUT_DLL_OLD`], which both export them.
    pub struct XInput: unsafe extern "system" {
        /// Reads the controller in slot `dwUserIndex`, 0 to 3, into
        /// `*pState`. Returns [`ERROR_SUCCESS`],
        /// [`ERROR_DEVICE_NOT_CONNECTED`] for an empty slot, or another
        /// error, such as [`ERROR_BAD_ARGUMENTS`] for a slot past the last.
        /// Safe: XInput checks the slot's number, and the reference is
        /// valid for writes.
        /// `Xinput.h`: `DWORD WINAPI XInputGetState(DWORD dwUserIndex,
        /// XINPUT_STATE* pState)`
        safe fn XInputGetState(dwUserIndex: u32, pState: &mut XINPUT_STATE) -> u32;
    }
}
