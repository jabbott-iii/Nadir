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

//! What the widgets read in one pass: the game's actions as a tick latched
//! them, the pointer, the wheel, and the keys and text typed since the
//! last pass.

use nadir_core::Vec2;
use nadir_input::UiEvent;

/// An action as a tick latched it: held, just pressed, just released.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Press {
    /// Held during the tick, or tapped in it.
    pub held: bool,
    /// Pressed since the last tick.
    pub just_pressed: bool,
    /// Released since the last tick.
    pub just_released: bool,
}

impl Press {
    /// Not held, nor pressed, nor released.
    pub const NONE: Self = Self {
        held: false,
        just_pressed: false,
        just_released: false,
    };

    /// Pressed since the last tick, and held.
    pub const PRESSED: Self = Self {
        held: true,
        just_pressed: true,
        just_released: false,
    };

    /// Held since before the last tick.
    pub const HELD: Self = Self {
        held: true,
        just_pressed: false,
        just_released: false,
    };

    /// Released since the last tick.
    pub const RELEASED: Self = Self {
        held: false,
        just_pressed: false,
        just_released: true,
    };
}

/// What a [`Ui`](crate::Ui) reads in one pass. The game makes it from its
/// own actions, which it binds to keys, a pad and the mouse as it likes;
/// the facade's `nadir::read_ui_input` makes one from the world. A test
/// writes one.
///
/// It borrows the keys and text typed since the last pass, which only a
/// text field that is being edited reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiInput<'a> {
    /// Moves the focus up.
    pub up: Press,
    /// Moves the focus down.
    pub down: Press,
    /// Moves the focus left, or steps a focused slider down.
    pub left: Press,
    /// Moves the focus right, or steps a focused slider up.
    pub right: Press,
    /// Activates the focused widget.
    pub confirm: Press,
    /// Goes back, which the game reads with
    /// [`UiPass::back`](crate::UiPass::back).
    pub back: Press,
    /// The click: the main mouse button, which presses and releases the
    /// widget under the pointer.
    pub click: Press,
    /// Opens the context menu of the focused widget
    /// ([`UiPass::context_menu`](crate::UiPass::context_menu)): the second
    /// mouse button, or a pad's button, as the game binds it. Pressed with
    /// the pointer over a widget, it focuses that widget first.
    pub menu: Press,
    /// Where the pointer is, in UI units, or `None` where that is not
    /// known.
    pub pointer: Option<Vec2>,
    /// How far the wheel turned since the last pass, in lines: +y away
    /// from the player, which scrolls up.
    pub wheel: Vec2,
    /// The UI's size, in its units.
    pub size: Vec2,
    /// The window's keys, with their repeats, and the text typed, since the
    /// last pass, in order: what a text field being edited reads.
    pub typed: &'a [UiEvent],
}

impl UiInput<'_> {
    /// Nothing pressed or typed, no pointer, the wheel still, and a UI of
    /// no size.
    pub const NONE: UiInput<'static> = UiInput {
        up: Press::NONE,
        down: Press::NONE,
        left: Press::NONE,
        right: Press::NONE,
        confirm: Press::NONE,
        back: Press::NONE,
        click: Press::NONE,
        menu: Press::NONE,
        pointer: None,
        wheel: Vec2::ZERO,
        size: Vec2::ZERO,
        typed: &[],
    };
}
