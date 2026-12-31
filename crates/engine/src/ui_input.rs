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

//! The facade's glue for the game UI toolkit ([`nadir_ui`], `nadir::ui`):
//! the window's UI events since the last tick, a tick's [`UiInput`] read
//! from the world (roadmap M15.2), and a press of the game's own action
//! for one (M15.3).

use nadir_ecs::World;
use nadir_input::{ActionSet, ActionState, Input, UiEvent, UiEvents};
use nadir_platform::Event;
use nadir_render::UiScale;
use nadir_ui::{Press, UiInput};

use crate::menu::{self, MenuActions, MenuInput};

/// The window's events that a UI reads, since the last tick: the keys with
/// their repeats, typed text, and the mouse, in order. A resource of every
/// [`App`](crate::App).
///
/// [`App::update`](crate::App::update) adds each frame's events, and
/// empties it after each tick, so that the first tick after some frames
/// sees what they all brought, and a second tick in one frame sees
/// nothing: a character is typed into a UI that runs in ticks once, though
/// frames come faster or slower than ticks. The frame's own events, for a
/// UI that runs in frames, are in [`UiEvents`].
///
/// While ticks do not run, as while a state loads, the events wait for the
/// next; at 4096, the oldest half is dropped, as [`UiEvents`] drops them.
/// The ticks of a [`FastForward`](crate::FastForward) see none, and those
/// that come while it runs are dropped. Replays do not hold them.
#[derive(Clone, Debug)]
pub struct TickUiEvents {
    events: UiEvents,
}

impl TickUiEvents {
    pub(crate) fn new() -> Self {
        Self {
            events: UiEvents::new(),
        }
    }

    pub(crate) fn handle(&mut self, event: &Event) {
        self.events.handle(event);
    }

    pub(crate) fn clear(&mut self) {
        self.events.clear();
    }

    /// The events since the last tick, oldest first.
    pub fn events(&self) -> &[UiEvent] {
        self.events.events()
    }
}

/// The tick's input for a [`Ui`](nadir_ui::Ui) of the game's `actions`,
/// drawn at `scale`, with `typed` the keys and text typed: each action as
/// the tick latched it, the pointer in the UI units of `scale`, and the
/// UI's size, as [`MenuInput::read`] reads them; and the wheel's turns in
/// the tick ([`Input::wheel`]). The menu press, which opens a context menu
/// ([`UiInput::menu`]), is none of the menu kit's actions: it is left
/// unpressed, for the game to read from an action of its own with
/// [`ui_press`]. Give it the [`TickUiEvents`]' events:
///
/// ```no_run
/// use nadir::prelude::*;
/// use nadir::menu::MenuActions;
/// use nadir::ui::{FontMeasure, Ui, UiStyle};
/// use nadir::{TickUiEvents, read_ui_input, ui_press};
///
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// # enum Nav { Up, Down, Left, Right, Confirm, Back, Click, Menu }
/// # impl ActionSet for Nav {
/// #     const ALL: &'static [Self] = &[];
/// #     fn index(self) -> usize { self as usize }
/// #     fn name(self) -> &'static str { "" }
/// #     fn kind(self) -> ActionKind { ActionKind::Button }
/// # }
/// # const NAV: MenuActions<Nav> = MenuActions {
/// #     up: Nav::Up, down: Nav::Down, left: Nav::Left, right: Nav::Right,
/// #     confirm: Nav::Confirm, back: Nav::Back, click: Nav::Click,
/// # };
/// /// The UI, its style and its font's measures, which the game added as
/// /// resources.
/// struct Screen {
///     ui: Ui,
///     style: UiStyle,
///     measure: FontMeasure,
/// }
///
/// fn screen_tick(world: &World, _: &Tick) {
///     let mut screen = world.resource_mut::<Screen>();
///     let screen = &mut *screen;
///     let typed = world.resource::<TickUiEvents>();
///     let mut input = read_ui_input(world, &NAV, screen.style.scale, typed.events());
///     // The right mouse button, say, opens context menus.
///     input.menu = ui_press(world, Nav::Menu);
///     {
///         let mut pass = screen.ui.begin(&input, &screen.style, &mut screen.measure);
///         if pass.button("Launch") {
///             // …
///         }
///     }
///     // A text field being edited holds the game's actions back.
///     let editing = screen.ui.editing().is_some();
///     world.resource_mut::<Input>().set_text_mode(editing);
/// }
///
/// fn screen_draw(world: &World, _: &Frame) {
///     let screen = world.resource::<Screen>();
///     screen.ui.draw(&mut world.resource_mut::<RenderFrame>().ui);
/// }
/// ```
///
/// # Panics
///
/// If the world lacks `ActionState<A>`, as [`MenuInput::read`] does.
pub fn read_ui_input<'a, A: ActionSet>(
    world: &World,
    actions: &MenuActions<A>,
    scale: UiScale,
    typed: &'a [UiEvent],
) -> UiInput<'a> {
    let input = MenuInput::read(world, actions, scale);
    let press = |press: menu::Press| Press {
        held: press.held,
        just_pressed: press.just_pressed,
        just_released: press.just_released,
    };
    UiInput {
        up: press(input.up),
        down: press(input.down),
        left: press(input.left),
        right: press(input.right),
        confirm: press(input.confirm),
        back: press(input.back),
        click: press(input.click),
        menu: Press::NONE,
        pointer: input.pointer,
        wheel: world.resource::<Input>().wheel(),
        size: input.size,
        typed,
    }
}

/// How the tick latched the game's `action`, as a UI's [`Press`]: for a
/// press of a [`UiInput`] that [`read_ui_input`] does not read, such as
/// [`UiInput::menu`].
///
/// # Panics
///
/// If the world lacks `ActionState<A>`: the game did not add `A`'s actions
/// ([`App::add_actions`](crate::App::add_actions)).
pub fn ui_press<A: ActionSet>(world: &World, action: A) -> Press {
    let press = menu::Press::of(&world.resource::<ActionState<A>>(), action);
    Press {
        held: press.held,
        just_pressed: press.just_pressed,
        just_released: press.just_released,
    }
}

#[cfg(test)]
mod tests;
