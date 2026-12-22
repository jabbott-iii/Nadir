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

//! A replay of a session with drags matches it (roadmap M16.3): a hold of
//! slots in nadir-ui's widgets, whose items the player drags by the pointer
//! and by the keys, made changes to the game by player commands
//! (ADR-0130). The session is recorded with its commands, and played back
//! into a new app over live input that drags other items: each tick of the
//! replay holds what the session's did.

use std::num::NonZeroU32;
use std::time::Duration;

use nadir::input::{ActionMap, ActionSet, ActionState, Binding, InputPlayer, InputRecorder};
use nadir::menu::MenuActions;
use nadir::prelude::*;
use nadir::render::{TextLayout, UiScale};
use nadir::ui::{GlyphAt, Item, TextMeasure, Ui, UiStyle};
use nadir::{
    Event, PlayerCommand, PlayerCommands, Replay, TickUiEvents, WindowSize, read_ui_input,
};
use nadir_core::GenIndex;

const TICK: Duration = Duration::from_nanos(16_666_667);

/// The UI's actions, from the keys and the left mouse button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Nav {
    Up,
    Down,
    Left,
    Right,
    Confirm,
    Back,
    Click,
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
    ];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        ["up", "down", "left", "right", "confirm", "back", "click"][self as usize]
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

fn actions() -> ActionMap<Nav> {
    let mut map = ActionMap::new().expect("a valid set");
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
    map
}

/// What the player drags: the item, and the slot it is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Cargo {
    item: u8,
    slot: u8,
}

/// The player's one command: an item moved, swapped with what was there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Move {
    from: u8,
    to: u8,
}

impl PlayerCommand for Move {
    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[self.from, self.to]);
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let [from, to] = *bytes else {
            return None;
        };
        Some(Self { from, to })
    }
}

/// The game's state: six slots, in a row of 16 by 16 each, at x 0, 16, …
/// The last takes items under 5 alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hold([Option<u8>; 6]);

/// Each character 4 wide, on lines 8 high.
struct Mono;

impl TextMeasure for Mono {
    fn line_height(&self) -> f32 {
        8.0
    }

    fn measure(&self, text: &str, _: &TextLayout) -> Vec2 {
        Vec2::new(text.chars().count() as f32 * 4.0, 8.0)
    }

    fn layout(&mut self, text: &str, layout: &TextLayout, out: &mut Vec<GlyphAt>) -> Vec2 {
        for (index, (byte, _)) in text.char_indices().enumerate() {
            let x = index as f32 * 4.0;
            out.push(GlyphAt {
                byte,
                x,
                advance: 4.0,
                line: 0,
            });
        }
        self.measure(text, layout)
    }
}

/// The hold's UI.
struct Screen {
    ui: Ui,
    style: UiStyle,
    measure: Mono,
}

/// What each tick left in the hold.
#[derive(Default)]
struct Seen(Vec<Hold>);

/// The recording, and the buffer of a tick's commands.
struct Recording(InputRecorder<Nav>, Vec<u8>);

fn handle<T>(index: u32) -> Handle<T> {
    Handle::new(GenIndex::new(index, NonZeroU32::MIN))
}

/// The hold's UI, run in the tick: each drop it accepts is sent as a move.
fn hold_ui(world: &World, _: &Tick) {
    let hold = *world.resource::<Hold>();
    let mut screen = world.resource_mut::<Screen>();
    let screen = &mut *screen;
    let typed = world.resource::<TickUiEvents>();
    let input = read_ui_input(world, &NAV, UiScale::Pixel(1), typed.events());
    let mut pass = screen.ui.begin(&input, &screen.style, &mut screen.measure);
    pass.open(pass.id("hold"), nadir::ui::Container::row());
    let sprite = SpriteDraw::new(handle(3), Vec2::ZERO, Vec2::splat(8.0));
    for (slot, item) in (0_u8..).zip(hold.0) {
        let item = item.map(|item| Item {
            payload: Cargo { item, slot },
            sprite,
        });
        let dropped = pass.slot(slot, Vec2::splat(16.0), item, |cargo| {
            slot != 5 || cargo.item < 5
        });
        if let Some(dropped) = dropped {
            world.resource_mut::<PlayerCommands<Move>>().send(Move {
                from: dropped.payload.slot,
                to: slot,
            });
        }
    }
    pass.close();
}

/// Makes the tick's moves, and notes what the hold holds after them.
fn make_moves(world: &World, _: &Tick) {
    let mut hold = world.resource_mut::<Hold>();
    for command in world.resource::<PlayerCommands<Move>>().iter() {
        hold.0
            .swap(usize::from(command.from), usize::from(command.to));
    }
    world.resource_mut::<Seen>().0.push(*hold);
}

fn record(world: &World, _: &Tick) {
    let state = world.resource::<ActionState<Nav>>();
    let commands = world.resource::<PlayerCommands<Move>>();
    let mut recording = world.resource_mut::<Recording>();
    let Recording(recorder, bytes) = &mut *recording;
    bytes.clear();
    commands.encode(bytes);
    recorder.record_with(&state, bytes);
}

fn hold_app() -> App {
    let mut app = App::new(Config::default())
        .add_actions(actions())
        .add_player_commands::<Move>()
        .insert_resource(Hold([Some(1), Some(7), Some(3), None, None, None]))
        .insert_resource(Seen::default())
        .insert_resource(Screen {
            ui: Ui::new(),
            style: UiStyle::new(handle(1), handle(2), Rect::new(Vec2::ZERO, Vec2::ONE)),
            measure: Mono,
        })
        .add_fixed_system(FixedStage::Input, "hold ui", hold_ui)
        .add_fixed_system(FixedStage::Gameplay, "make moves", make_moves);
    // The window shows the 480 by 270 UI at 1:1.
    *app.world_mut().resource_mut::<WindowSize>() = WindowSize(UVec2::new(480, 270));
    app
}

/// The middle of the slot `slot`.
fn center(slot: u8) -> Vec2 {
    Vec2::new(8.0 + 16.0 * f32::from(slot), 8.0)
}

fn mouse_to(slot: u8) -> Event {
    Event::MouseMoved(center(slot))
}

fn click(pressed: bool) -> Event {
    Event::MouseButton {
        button: MouseButton::Left,
        pressed,
    }
}

fn key(key: Key, pressed: bool) -> Event {
    Event::Key {
        key,
        pressed,
        repeat: false,
    }
}

/// A tap of `pressed`: down in one tick, up in the next.
fn tap(pressed: Key) -> [Vec<Event>; 2] {
    [vec![key(pressed, true)], vec![key(pressed, false)]]
}

/// The session, a frame of one tick each: the pointer drags slot 0's item
/// to slot 3; the keys carry slot 1's, a 7, to slot 5, which refuses it,
/// so it goes back; then the keys carry slot 2's to slot 4; and last the
/// pointer drags slot 4's onto slot 3's, which swaps them.
fn session() -> Vec<Vec<Event>> {
    let mut frames = vec![
        vec![],
        vec![mouse_to(0), click(true)],
        vec![Event::MouseMoved(center(0) + Vec2::new(5.0, 0.0))],
        vec![mouse_to(2)],
        vec![mouse_to(3)],
        vec![click(false)],
        // The pointer leaves the hold, so that it focuses nothing more.
        vec![Event::MouseMoved(Vec2::new(200.0, 100.0))],
    ];
    // The keys' focus is on slot 3, where the pointer dropped: left twice
    // to slot 1.
    frames.extend(tap(Key::Left));
    frames.extend(tap(Key::Left));
    frames.extend(tap(Key::Enter));
    for _ in 0..4 {
        frames.extend(tap(Key::Right));
    }
    frames.extend(tap(Key::Enter));
    // Back on slot 1: right to 2, carry it, right twice to 4, drop.
    frames.extend(tap(Key::Right));
    frames.extend(tap(Key::Enter));
    frames.extend(tap(Key::Right));
    frames.extend(tap(Key::Right));
    frames.extend(tap(Key::Enter));
    frames.extend([
        vec![mouse_to(4), click(true)],
        vec![Event::MouseMoved(center(4) - Vec2::new(5.0, 0.0))],
        vec![mouse_to(3)],
        vec![click(false)],
        vec![],
    ]);
    frames
}

#[test]
fn a_replay_of_a_session_with_drags_holds_what_the_session_did() {
    let mut app = hold_app()
        .insert_resource(Recording(
            InputRecorder::with_commands().expect("a valid set"),
            Vec::new(),
        ))
        .add_fixed_system(FixedStage::Cleanup, "record", record);
    for frame in session() {
        app.update(TICK, &frame);
    }
    let session = std::mem::take(&mut app.world().resource_mut::<Seen>().0);
    assert_eq!(
        session.last(),
        Some(&Hold([None, Some(7), None, Some(3), Some(1), None])),
        "slot 0's 1 went to 3, then swapped with slot 2's 3 put in 4"
    );
    let moves = session.windows(2).filter(|pair| pair[0] != pair[1]).count();
    assert_eq!(moves, 3, "three drops were accepted, and one refused");
    let recording: &'static [u8] = Box::leak(
        app.world()
            .resource::<Recording>()
            .0
            .bytes()
            .to_vec()
            .into_boxed_slice(),
    );

    // The live input of the replay drags slot 2's item to slot 4 by the
    // pointer, and slot 0's by the keys: dropped, as the replay's commands
    // are the tick's.
    let player = InputPlayer::<Nav>::new(recording).expect("a replay with commands");
    let mut replay = hold_app().play_replay(player);
    let mut live = vec![
        vec![],
        vec![mouse_to(2), click(true)],
        vec![mouse_to(3)],
        vec![mouse_to(4)],
        vec![click(false)],
    ];
    live.extend(tap(Key::Right));
    live.extend(tap(Key::Enter));
    live.extend(tap(Key::Right));
    live.extend(tap(Key::Enter));
    live.resize(session.len(), Vec::new());
    for frame in &live {
        replay.update(TICK, frame);
    }
    let ticks = u64::try_from(session.len()).expect("a short session");
    assert_eq!(
        *replay.world().resource::<Replay>(),
        Replay::Ended { ticks }
    );
    assert_eq!(replay.world().resource::<Seen>().0, session);
}
