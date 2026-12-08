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

//! Gamepads on Windows, through XInput, which reads Xbox controllers and the
//! controllers that act as one, in four slots.
//!
//! XInput sends nothing: the gamepads read each slot at each poll, and
//! report what changed. Reading an empty slot is slow, so an empty slot is
//! read again only a second after the last time, and after the first poll,
//! which reads all four, at most one empty slot is read a poll, so that the
//! cost is spread over the frames.
//!
//! XInput is loaded while the program runs, from the system's own folder:
//! `xinput1_4.dll`, which every Windows from 8 on has, or `xinput9_1_0.dll`.
//! Without either, there are no gamepads, and a warning says why.

use core::ffi::{CStr, c_void};
use core::ptr::{self, NonNull};
use std::io;
use std::time::{Duration, Instant};

use nadir_core::log::{debug, info, warn};
use nadir_core::{GamepadAxis, GamepadButton};
use nadir_sys::dynlib::Library;
use nadir_sys::windows::kernel32::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use nadir_sys::windows::xinput::{
    ERROR_SUCCESS, XINPUT_DLL, XINPUT_DLL_OLD, XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B,
    XINPUT_GAMEPAD_BACK, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT,
    XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER,
    XINPUT_GAMEPAD_LEFT_THUMB, XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB,
    XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XInput,
    XUSER_MAX_COUNT,
};

use super::wide;
use crate::{Event, GamepadFamily, GamepadId, GamepadState};

/// How long an empty slot waits before it is read again.
const PROBE: Duration = Duration::from_secs(1);

/// XInput's slots.
const SLOTS: usize = XUSER_MAX_COUNT as usize;

/// Each of XInput's buttons, and the place it is on the pad. XInput's public
/// `XInputGetState` has no bit for the Guide button, so it is never
/// reported.
const BUTTONS: [(u16, GamepadButton); 14] = [
    (XINPUT_GAMEPAD_A, GamepadButton::A),
    (XINPUT_GAMEPAD_B, GamepadButton::B),
    (XINPUT_GAMEPAD_X, GamepadButton::X),
    (XINPUT_GAMEPAD_Y, GamepadButton::Y),
    (XINPUT_GAMEPAD_LEFT_SHOULDER, GamepadButton::LeftBumper),
    (XINPUT_GAMEPAD_RIGHT_SHOULDER, GamepadButton::RightBumper),
    (XINPUT_GAMEPAD_BACK, GamepadButton::Back),
    (XINPUT_GAMEPAD_START, GamepadButton::Start),
    (XINPUT_GAMEPAD_LEFT_THUMB, GamepadButton::LeftStick),
    (XINPUT_GAMEPAD_RIGHT_THUMB, GamepadButton::RightStick),
    (XINPUT_GAMEPAD_DPAD_UP, GamepadButton::DPadUp),
    (XINPUT_GAMEPAD_DPAD_DOWN, GamepadButton::DPadDown),
    (XINPUT_GAMEPAD_DPAD_LEFT, GamepadButton::DPadLeft),
    (XINPUT_GAMEPAD_DPAD_RIGHT, GamepadButton::DPadRight),
];

/// What reading a slot gave: its pad's state, or `XInputGetState`'s error,
/// such as `ERROR_DEVICE_NOT_CONNECTED` for an empty slot.
type Reading = Result<XINPUT_GAMEPAD, u32>;

/// The gamepads that XInput reads.
pub(crate) struct Gamepads {
    /// XInput's table, unless neither of its DLLs could be loaded.
    xinput: Option<XInput>,
    pads: Pads,
}

impl Gamepads {
    /// Loads XInput. The pads already plugged in are reported by the first
    /// poll. Fails never: without XInput, no pad is ever reported, and a
    /// warning says why.
    pub(crate) fn new() -> Self {
        Self {
            xinput: load(),
            pads: Pads::new(),
        }
    }

    /// Appends what happened to the gamepads since the last poll.
    pub(crate) fn poll(&mut self, out: &mut Vec<Event>) {
        let Some(xinput) = &self.xinput else {
            return;
        };
        self.pads
            .poll(Instant::now(), |slot| read(xinput, slot), out);
    }

    /// The state of the pad `id`, while it is plugged in.
    pub(crate) fn state(&self, id: GamepadId) -> Option<&GamepadState> {
        self.pads.state(id)
    }
}

/// Reads XInput's slot `slot`.
fn read(xinput: &XInput, slot: u32) -> Reading {
    let mut state = XINPUT_STATE::default();
    match (xinput.XInputGetState)(slot, &mut state) {
        ERROR_SUCCESS => Ok(state.Gamepad),
        error => Err(error),
    }
}

/// A slot of XInput's.
#[derive(Debug)]
enum Slot {
    /// A pad, which is read at every poll.
    Pad { id: GamepadId, state: GamepadState },
    /// No pad: read again from `due` on, or at the next chance if `None`.
    Empty { due: Option<Instant> },
}

/// The slots, and what has been reported of them, apart from XInput, so that
/// the tests can read the slots for it.
struct Pads {
    slots: [Slot; SLOTS],
    /// The number of the next pad's id.
    next_id: u32,
    /// Whether the first poll, which reads every slot, has run.
    polled: bool,
    /// Whether the warning that no ids are left has been given.
    spent: bool,
}

impl Pads {
    fn new() -> Self {
        Self {
            slots: [const { Slot::Empty { due: None } }; SLOTS],
            next_id: 1,
            polled: false,
            spent: false,
        }
    }

    /// Reads every pad, then the empty slots that are due, at `now`, with
    /// `read`, and reports what changed.
    fn poll(&mut self, now: Instant, mut read: impl FnMut(u32) -> Reading, out: &mut Vec<Event>) {
        let mut probes = if self.polled { 1 } else { SLOTS };
        self.polled = true;
        for (index, slot) in self.slots.iter_mut().enumerate() {
            let Slot::Pad { id, state } = slot else {
                continue;
            };
            match read(number(index)) {
                Ok(gamepad) => apply(&gamepad, *id, state, out),
                Err(error) => {
                    debug!(
                        "gamepad {} cannot be read ({}), and is taken as unplugged",
                        id.raw(),
                        io::Error::from_raw_os_error(error.cast_signed()),
                    );
                    state.rest(*id, out);
                    out.push(Event::GamepadDisconnected(*id));
                    info!("gamepad {} disconnected: {:?}", id.raw(), state.name());
                    *slot = Slot::Empty {
                        due: Some(now + PROBE),
                    };
                }
            }
        }
        while probes > 0 {
            let Some(index) = self.next_due(now) else {
                break;
            };
            probes -= 1;
            // Every id is a number of its own, and the last one is never
            // given, as on Linux.
            let Some(after) = self.next_id.checked_add(1) else {
                if !self.spent {
                    self.spent = true;
                    warn!("no gamepad ids are left: a gamepad plugged in from now on is left out");
                }
                break;
            };
            match read(number(index)) {
                Ok(gamepad) => {
                    let id = GamepadId::from_raw(self.next_id);
                    self.next_id = after;
                    let name = format!("XInput controller {}", index + 1);
                    info!(
                        "gamepad {} connected: {name:?}, in XInput's slot {}, of the Xbox family",
                        id.raw(),
                        index + 1,
                    );
                    out.push(Event::GamepadConnected(id));
                    let mut state = GamepadState::new(name, GamepadFamily::Xbox);
                    apply(&gamepad, id, &mut state, out);
                    self.slots[index] = Slot::Pad { id, state };
                }
                Err(_) => {
                    self.slots[index] = Slot::Empty {
                        due: Some(now + PROBE),
                    };
                }
            }
        }
    }

    /// The empty slot that has been due the longest at `now`, if any: one
    /// never read first, then by when it was due, then by its number.
    fn next_due(&self, now: Instant) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| match *slot {
                Slot::Empty { due } if due.is_none_or(|due| due <= now) => Some((due, index)),
                Slot::Empty { .. } | Slot::Pad { .. } => None,
            })
            .min()
            .map(|(_, index)| index)
    }

    /// The state of the pad `id`, while it is plugged in.
    fn state(&self, id: GamepadId) -> Option<&GamepadState> {
        self.slots.iter().find_map(|slot| match slot {
            Slot::Pad { id: pad, state } if *pad == id => Some(state),
            Slot::Pad { .. } | Slot::Empty { .. } => None,
        })
    }
}

/// The number XInput gives the slot at `index`.
fn number(index: usize) -> u32 {
    u32::try_from(index).expect("there are four slots")
}

/// Sets `state` to what XInput read, reporting each change.
fn apply(gamepad: &XINPUT_GAMEPAD, id: GamepadId, state: &mut GamepadState, out: &mut Vec<Event>) {
    for (bit, button) in BUTTONS {
        state.set_button(id, button, gamepad.wButtons & bit != 0, out);
    }
    let axes = [
        (GamepadAxis::LeftX, stick(gamepad.sThumbLX)),
        (GamepadAxis::LeftY, down(gamepad.sThumbLY)),
        (GamepadAxis::RightX, stick(gamepad.sThumbRX)),
        (GamepadAxis::RightY, down(gamepad.sThumbRY)),
        (GamepadAxis::LeftTrigger, trigger(gamepad.bLeftTrigger)),
        (GamepadAxis::RightTrigger, trigger(gamepad.bRightTrigger)),
    ];
    for (axis, value) in axes {
        state.set_axis(id, axis, value, out);
    }
}

/// A stick's axis, from -1 to 1: XInput's -32768 to 32767, each side in a
/// straight line, so that both ends are reached and 0 stays 0.
fn stick(value: i16) -> f32 {
    if value < 0 {
        f32::from(value) / 32768.0
    } else {
        f32::from(value) / 32767.0
    }
}

/// A stick's y, with +Y down: XInput's is positive up.
fn down(value: i16) -> f32 {
    // Subtracted from 0, not negated, so that a stick at rest is 0, not -0.
    0.0 - stick(value)
}

/// A trigger, from 0 to 1: XInput's 0 to 255.
fn trigger(value: u8) -> f32 {
    f32::from(value) / 255.0
}

/// A DLL from the system's folder, which is never freed: XInput's here, and
/// DbgHelp for crash dumps.
pub(super) struct Module(NonNull<c_void>);

impl Module {
    /// Loads the DLL `name` from the system's folder alone, so that a DLL of
    /// that name beside the program is never loaded in its place.
    pub(super) fn system(name: &str) -> io::Result<Self> {
        let name = wide(name);
        // SAFETY: the name ends with a NUL, the file handle is null, and the
        // only DLLs loaded through this are XInput's and DbgHelp, system DLLs
        // that are sound to load into any process.
        let module =
            unsafe { LoadLibraryExW(name.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        NonNull::new(module)
            .map(Self)
            .ok_or_else(io::Error::last_os_error)
    }
}

impl Library for Module {
    fn symbol(&self, name: &CStr) -> *const c_void {
        // SAFETY: the module is loaded, and never freed, and the name ends
        // with a NUL.
        unsafe { GetProcAddress(self.0.as_ptr(), name.as_ptr()) }
    }
}

/// Loads XInput: its newer DLL, or the older one. Returns `None`, with a
/// warning, if neither loads.
fn load() -> Option<XInput> {
    let mut failures = Vec::new();
    for name in [XINPUT_DLL, XINPUT_DLL_OLD] {
        let module = match Module::system(name) {
            Ok(module) => module,
            Err(error) => {
                failures.push(format!("{name}: {error}"));
                continue;
            }
        };
        // SAFETY: the module is one of XInput's DLLs, which the table was
        // written for, and it is never freed.
        match unsafe { XInput::load(&module) } {
            Ok(xinput) => {
                debug!("gamepads are read through {name}");
                return Some(xinput);
            }
            Err(missing) => failures.push(format!("{name}: {missing}")),
        }
    }
    warn!(
        "no gamepads: XInput cannot be loaded ({})",
        failures.join("; ")
    );
    None
}

#[cfg(test)]
mod tests {
    use nadir_core::log;
    use nadir_sys::windows::xinput::{ERROR_BAD_ARGUMENTS, ERROR_DEVICE_NOT_CONNECTED};

    use super::*;

    /// XInput's four slots, as a test sets them, and each slot read, in
    /// order.
    #[derive(Default)]
    struct Fake {
        slots: [Option<XINPUT_GAMEPAD>; SLOTS],
        /// The error an empty slot gives.
        empty: Option<u32>,
        reads: Vec<u32>,
    }

    impl Fake {
        fn read(&mut self, slot: u32) -> Reading {
            self.reads.push(slot);
            let index = usize::try_from(slot).expect("a slot's number fits");
            self.slots[index].ok_or(self.empty.unwrap_or(ERROR_DEVICE_NOT_CONNECTED))
        }
    }

    /// The pads, polled `ms` milliseconds after `start`.
    fn poll(pads: &mut Pads, fake: &mut Fake, start: Instant, ms: u64) -> Vec<Event> {
        let mut out = Vec::new();
        let now = start + Duration::from_millis(ms);
        pads.poll(now, |slot| fake.read(slot), &mut out);
        out
    }

    /// The reads since the last call.
    fn reads(fake: &mut Fake) -> Vec<u32> {
        std::mem::take(&mut fake.reads)
    }

    fn pressing(buttons: u16) -> XINPUT_GAMEPAD {
        XINPUT_GAMEPAD {
            wButtons: buttons,
            ..XINPUT_GAMEPAD::default()
        }
    }

    fn button(id: u32, button: GamepadButton, pressed: bool) -> Event {
        Event::GamepadButton {
            id: GamepadId::from_raw(id),
            button,
            pressed,
        }
    }

    fn axis(id: u32, axis: GamepadAxis, value: f32) -> Event {
        Event::GamepadAxis {
            id: GamepadId::from_raw(id),
            axis,
            value,
        }
    }

    fn connected(id: u32) -> Event {
        Event::GamepadConnected(GamepadId::from_raw(id))
    }

    fn disconnected(id: u32) -> Event {
        Event::GamepadDisconnected(GamepadId::from_raw(id))
    }

    /// Whether the log's last records include a line that contains `text`.
    fn logged(text: &str) -> bool {
        log::tail(log::RING_CAPACITY)
            .iter()
            .any(|line| line.contains(text))
    }

    #[test]
    fn the_first_poll_reports_each_pad_there_at_rest_then_what_it_holds() {
        let mut fake = Fake::default();
        fake.slots[1] = Some(XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A,
            sThumbLX: 16384,
            ..XINPUT_GAMEPAD::default()
        });
        fake.slots[3] = Some(pressing(XINPUT_GAMEPAD_Y));
        let (mut pads, start) = (Pads::new(), Instant::now());

        assert_eq!(
            poll(&mut pads, &mut fake, start, 0),
            [
                connected(1),
                button(1, GamepadButton::A, true),
                axis(1, GamepadAxis::LeftX, 16384.0 / 32767.0),
                connected(2),
                button(2, GamepadButton::Y, true),
            ]
        );
        assert_eq!(reads(&mut fake), [0, 1, 2, 3]);
        let state = pads
            .state(GamepadId::from_raw(1))
            .expect("pad 1 is plugged in");
        assert_eq!(state.name(), "XInput controller 2");
        assert_eq!(state.family(), GamepadFamily::Xbox);
        assert!(state.pressed(GamepadButton::A));
        assert_eq!(
            pads.state(GamepadId::from_raw(2)).map(GamepadState::name),
            Some("XInput controller 4")
        );
        assert!(pads.state(GamepadId::from_raw(3)).is_none());
    }

    #[test]
    fn each_of_xinput_s_buttons_is_its_place_and_no_other_bit_is_a_button() {
        let places = [
            (0x1000, GamepadButton::A),
            (0x2000, GamepadButton::B),
            (0x4000, GamepadButton::X),
            (0x8000, GamepadButton::Y),
            (0x0100, GamepadButton::LeftBumper),
            (0x0200, GamepadButton::RightBumper),
            (0x0020, GamepadButton::Back),
            (0x0010, GamepadButton::Start),
            (0x0040, GamepadButton::LeftStick),
            (0x0080, GamepadButton::RightStick),
            (0x0001, GamepadButton::DPadUp),
            (0x0002, GamepadButton::DPadDown),
            (0x0004, GamepadButton::DPadLeft),
            (0x0008, GamepadButton::DPadRight),
        ];
        for (bit, place) in places {
            let mut state = GamepadState::new("pad".to_string(), GamepadFamily::Xbox);
            let mut out = Vec::new();
            apply(&pressing(bit), GamepadId::from_raw(1), &mut state, &mut out);
            assert_eq!(out, [button(1, place, true)], "{bit:#06x}");
        }
        // 0x0400 is the Guide button's bit in XInput's private
        // `XInputGetStateEx`, and 0x0800 is no button's.
        let mut state = GamepadState::new("pad".to_string(), GamepadFamily::Xbox);
        let mut out = Vec::new();
        apply(
            &pressing(0x0C00),
            GamepadId::from_raw(1),
            &mut state,
            &mut out,
        );
        assert_eq!(out, []);
        assert!(!state.pressed(GamepadButton::Guide));
    }

    #[test]
    fn sticks_run_from_minus_one_to_one_with_y_down_and_triggers_from_zero_to_one() {
        assert_eq!(stick(-32768), -1.0);
        assert_eq!(stick(32767), 1.0);
        assert_eq!(stick(0), 0.0);
        assert_eq!(stick(-16384), -0.5);
        assert_eq!(stick(1), 1.0 / 32767.0);
        assert_eq!(down(32767), -1.0);
        assert_eq!(down(-32768), 1.0);
        assert!(down(0).is_sign_positive(), "a stick at rest is 0, not -0");
        assert_eq!(trigger(0), 0.0);
        assert_eq!(trigger(255), 1.0);
        assert_eq!(trigger(51), 0.2);

        let gamepad = XINPUT_GAMEPAD {
            wButtons: 0,
            bLeftTrigger: 255,
            bRightTrigger: 51,
            sThumbLX: -32768,
            sThumbLY: 32767,
            sThumbRX: 32767,
            sThumbRY: -32768,
        };
        let mut state = GamepadState::new("pad".to_string(), GamepadFamily::Xbox);
        let mut out = Vec::new();
        apply(&gamepad, GamepadId::from_raw(1), &mut state, &mut out);
        assert_eq!(
            out,
            [
                axis(1, GamepadAxis::LeftX, -1.0),
                axis(1, GamepadAxis::LeftY, -1.0),
                axis(1, GamepadAxis::RightX, 1.0),
                axis(1, GamepadAxis::RightY, 1.0),
                axis(1, GamepadAxis::LeftTrigger, 1.0),
                axis(1, GamepadAxis::RightTrigger, 0.2),
            ]
        );
    }

    #[test]
    fn a_pad_is_read_at_every_poll_and_only_its_changes_are_reported() {
        let mut fake = Fake::default();
        fake.slots[0] = Some(pressing(XINPUT_GAMEPAD_A));
        let (mut pads, start) = (Pads::new(), Instant::now());
        poll(&mut pads, &mut fake, start, 0);
        reads(&mut fake);

        assert_eq!(poll(&mut pads, &mut fake, start, 1), []);
        fake.slots[0] = Some(pressing(XINPUT_GAMEPAD_A | XINPUT_GAMEPAD_B));
        assert_eq!(
            poll(&mut pads, &mut fake, start, 2),
            [button(1, GamepadButton::B, true)]
        );
        fake.slots[0] = Some(XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_B,
            bRightTrigger: 255,
            ..XINPUT_GAMEPAD::default()
        });
        assert_eq!(
            poll(&mut pads, &mut fake, start, 3),
            [
                button(1, GamepadButton::A, false),
                axis(1, GamepadAxis::RightTrigger, 1.0),
            ]
        );
        // The pad, every poll; the empty slots not yet, as none is due.
        assert_eq!(reads(&mut fake), [0, 0, 0]);
    }

    #[test]
    fn a_pad_that_cannot_be_read_lets_go_then_is_disconnected_and_its_slot_waits() {
        let mut fake = Fake::default();
        fake.slots[2] = Some(XINPUT_GAMEPAD {
            wButtons: XINPUT_GAMEPAD_A,
            bLeftTrigger: 255,
            ..XINPUT_GAMEPAD::default()
        });
        let (mut pads, start) = (Pads::new(), Instant::now());
        poll(&mut pads, &mut fake, start, 0);
        reads(&mut fake);

        // Any error, not only an empty slot's, as XInput says nothing more.
        fake.slots[2] = None;
        fake.empty = Some(5);
        assert_eq!(
            poll(&mut pads, &mut fake, start, 10),
            [
                button(1, GamepadButton::A, false),
                axis(1, GamepadAxis::LeftTrigger, 0.0),
                disconnected(1),
            ]
        );
        assert!(pads.state(GamepadId::from_raw(1)).is_none());
        assert!(logged(r#"gamepad 1 disconnected: "XInput controller 3""#));
        // Read, failed: then the other slots, due since the first poll,
        // one a poll.
        assert_eq!(reads(&mut fake), [2]);
        for ms in [1000, 1001, 1002] {
            poll(&mut pads, &mut fake, start, ms);
        }
        assert_eq!(reads(&mut fake), [0, 1, 3]);
        // The pad's slot, a second after it failed, and not before.
        poll(&mut pads, &mut fake, start, 1009);
        assert_eq!(reads(&mut fake), []);
        poll(&mut pads, &mut fake, start, 1010);
        assert_eq!(reads(&mut fake), [2]);
    }

    #[test]
    fn after_the_first_poll_one_due_slot_is_read_a_poll_each_at_most_once_a_second() {
        let mut fake = Fake::default();
        let (mut pads, start) = (Pads::new(), Instant::now());
        assert_eq!(poll(&mut pads, &mut fake, start, 0), []);
        assert_eq!(reads(&mut fake), [0, 1, 2, 3]);

        let mut seen = Vec::new();
        for ms in (16..=3000).step_by(16) {
            poll(&mut pads, &mut fake, start, ms);
            for slot in reads(&mut fake) {
                seen.push((ms, slot));
            }
        }
        // Spread over the frames after each second, and never two in one.
        assert_eq!(
            seen,
            [
                (1008, 0),
                (1024, 1),
                (1040, 2),
                (1056, 3),
                (2016, 0),
                (2032, 1),
                (2048, 2),
                (2064, 3),
            ]
        );
    }

    #[test]
    fn a_pad_plugged_in_is_seen_within_a_second_and_again_is_a_new_pad() {
        let mut fake = Fake::default();
        let (mut pads, start) = (Pads::new(), Instant::now());
        poll(&mut pads, &mut fake, start, 0);

        fake.slots[0] = Some(XINPUT_GAMEPAD::default());
        assert_eq!(poll(&mut pads, &mut fake, start, 999), []);
        assert_eq!(poll(&mut pads, &mut fake, start, 1000), [connected(1)]);
        assert!(logged(
            r#"gamepad 1 connected: "XInput controller 1", in XInput's slot 1, of the Xbox family"#
        ));

        fake.slots[0] = None;
        assert_eq!(poll(&mut pads, &mut fake, start, 1100), [disconnected(1)]);
        fake.slots[0] = Some(pressing(XINPUT_GAMEPAD_START));
        // The other slots come due first, from the second second.
        for ms in [2000, 2001, 2002] {
            assert_eq!(poll(&mut pads, &mut fake, start, ms), []);
        }
        assert_eq!(
            poll(&mut pads, &mut fake, start, 2100),
            [connected(2), button(2, GamepadButton::Start, true)]
        );
    }

    #[test]
    fn when_no_ids_are_left_a_pad_is_left_out_and_that_is_said_once() {
        let mut fake = Fake::default();
        fake.slots[0] = Some(XINPUT_GAMEPAD::default());
        fake.slots[1] = Some(XINPUT_GAMEPAD::default());
        let (mut pads, start) = (Pads::new(), Instant::now());
        pads.next_id = u32::MAX - 1;

        assert_eq!(
            poll(&mut pads, &mut fake, start, 0),
            [connected(u32::MAX - 1)]
        );
        assert!(logged("no gamepad ids are left"));
        assert!(pads.spent);
        // The last id is never given, and slot 1 is not read for it.
        assert_eq!(reads(&mut fake), [0]);
        assert_eq!(poll(&mut pads, &mut fake, start, 5000), []);
        assert_eq!(reads(&mut fake), [0]);
        // Only this test runs out of ids. Its warning may have left the
        // ring by now, as the tests share it, but it is never there twice.
        let warnings = log::tail(log::RING_CAPACITY)
            .iter()
            .filter(|line| line.contains("no gamepad ids are left"))
            .count();
        assert!(warnings <= 1, "{warnings} warnings");
    }

    #[test]
    fn the_system_s_xinput_reads_each_slot_or_says_it_is_empty_and_refuses_a_fifth() {
        let xinput = load().expect("Windows has XInput");
        for slot in 0..XUSER_MAX_COUNT {
            // A pad may be plugged in where this runs.
            if let Err(error) = read(&xinput, slot) {
                assert_eq!(error, ERROR_DEVICE_NOT_CONNECTED, "slot {slot}");
            }
        }
        assert_eq!(read(&xinput, XUSER_MAX_COUNT), Err(ERROR_BAD_ARGUMENTS));
    }
}
