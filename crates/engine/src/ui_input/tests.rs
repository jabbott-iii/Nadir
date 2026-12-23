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

use std::sync::Arc;
use std::time::Duration;

use nadir_core::time::Tick;
use nadir_core::{Key, MouseButton, UVec2, Vec2};
use nadir_ecs::FixedStage;
use nadir_input::{ActionKind, ActionMap, Binding};

use super::*;
use crate::sync_cells::SyncRefCell;
use crate::{App, Config, WindowSize};

const TICK: Duration = Duration::from_nanos(16_666_667);

/// What each tick saw of the events since the last.
type Seen = Arc<SyncRefCell<Vec<Vec<UiEvent>>>>;

fn watch(world: &World, _: &Tick) {
    let events = world.resource::<TickUiEvents>().events().to_vec();
    world.resource::<Seen>().borrow_mut().push(events);
}

fn text(character: char) -> Event {
    Event::Text(character)
}

#[test]
fn a_tick_sees_the_events_of_every_frame_since_the_last_tick_once() {
    let seen = Seen::default();
    let mut app = App::new(Config::default())
        .insert_resource(Arc::clone(&seen))
        .add_fixed_system(FixedStage::Input, "watch", watch);
    // Two frames with no tick, then one with a tick.
    app.update(Duration::ZERO, &[text('a')]);
    app.update(Duration::from_millis(5), &[text('b')]);
    app.update(TICK, &[text('c'), Event::Resized(UVec2::new(8, 8))]);
    // A frame of two ticks: the second sees nothing.
    app.update(2 * TICK, &[text('d')]);
    let texts = |characters: &[char]| {
        characters
            .iter()
            .map(|c| UiEvent::Text(*c))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        *seen.borrow(),
        [texts(&['a', 'b', 'c']), texts(&['d']), texts(&[])]
    );
    assert!(app.world().resource::<TickUiEvents>().events().is_empty());
    // The frame's own events are only the last frame's.
    assert_eq!(
        app.world().resource::<UiEvents>().events(),
        [UiEvent::Text('d')]
    );
}

/// The UI's actions, for reading them from an app's world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nav {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Click,
    Menu,
}

impl ActionSet for Nav {
    const ALL: &'static [Self] = &[
        Nav::Up,
        Nav::Down,
        Nav::Left,
        Nav::Right,
        Nav::Confirm,
        Nav::Back,
        Nav::Click,
        Nav::Menu,
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        [
            "up", "down", "left", "right", "confirm", "back", "click", "menu",
        ][self as usize]
    }

    fn kind(self) -> ActionKind {
        ActionKind::Button
    }
}

const NAV: MenuActions<Nav> = MenuActions {
    up: Nav::Up,
    down: Nav::Down,
    left: Nav::Left,
    right: Nav::Right,
    confirm: Nav::Confirm,
    back: Nav::Back,
    click: Nav::Click,
};

#[test]
fn the_input_is_read_from_the_actions_the_pointer_and_the_wheel() {
    let mut map = ActionMap::<Nav>::new().expect("a valid set");
    for (action, key) in [
        (Nav::Up, Key::Up),
        (Nav::Down, Key::Down),
        (Nav::Left, Key::Left),
        (Nav::Right, Key::Right),
        (Nav::Confirm, Key::Enter),
        (Nav::Back, Key::Escape),
    ] {
        map.bind(action, 0, Binding::Key(key)).expect("fits");
    }
    map.bind(Nav::Click, 0, Binding::MouseButton(MouseButton::Left))
        .expect("fits");
    let mut app = App::new(Config::default()).add_actions(map);
    *app.world_mut().resource_mut::<WindowSize>() = WindowSize(UVec2::new(1280, 720));
    let key = |key| Event::Key {
        key,
        pressed: true,
        repeat: false,
    };
    app.update(
        TICK,
        &[
            key(Key::Down),
            key(Key::Escape),
            Event::MouseMoved(Vec2::new(500.0, 300.0)),
            Event::MouseWheel(Vec2::new(0.0, -2.0)),
            Event::MouseButton {
                button: MouseButton::Left,
                pressed: true,
            },
        ],
    );
    let typed = [UiEvent::Text('z')];
    let input = read_ui_input(app.world(), &NAV, UiScale::Pixel(1), &typed);
    let tap = Press {
        held: true,
        just_pressed: true,
        just_released: false,
    };
    assert_eq!(
        (input.down, input.back, input.click, input.up, input.confirm),
        (tap, tap, tap, Press::NONE, Press::NONE)
    );
    assert_eq!((input.left, input.right), (Press::NONE, Press::NONE));
    // The 480 × 270 image twice over in 1280 × 720, with bars of 160 and 90.
    assert_eq!(input.pointer, Some(Vec2::new(170.0, 105.0)));
    assert_eq!(input.size, Vec2::new(480.0, 270.0));
    assert_eq!(input.wheel, Vec2::new(0.0, -2.0));
    assert_eq!(input.typed, typed);
}

#[test]
fn the_menu_press_is_the_game_s_own_action() {
    let mut map = ActionMap::<Nav>::new().expect("a valid set");
    map.bind(Nav::Menu, 0, Binding::MouseButton(MouseButton::Right))
        .expect("fits");
    let mut app = App::new(Config::default()).add_actions(map);
    let right = |pressed| Event::MouseButton {
        button: MouseButton::Right,
        pressed,
    };
    app.update(TICK, &[right(true)]);
    let input = read_ui_input(app.world(), &NAV, UiScale::Pixel(1), &[]);
    assert_eq!(
        input.menu,
        Press::NONE,
        "read_ui_input leaves it to the game"
    );
    assert_eq!(ui_press(app.world(), Nav::Menu), Press::PRESSED);
    assert_eq!(ui_press(app.world(), Nav::Click), Press::NONE);
    app.update(TICK, &[]);
    assert_eq!(ui_press(app.world(), Nav::Menu), Press::HELD);
    app.update(TICK, &[right(false)]);
    assert_eq!(ui_press(app.world(), Nav::Menu), Press::RELEASED);
}
