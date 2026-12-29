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

//! The tests of the speed and the lag.

use nadir_collision::Shape;
use nadir_core::time::Tick;
use nadir_core::{Key, Vec2};
use nadir_ecs::{Entity, Events, FixedStage, FrameStage};
use nadir_input::{
    ActionKind, ActionMap, ActionSet, ActionState, Binding, Input, UiEvent, UiEvents,
};
use nadir_render::RenderFrame;
use nadir_scene::{GameState, LevelId};

use super::*;
use crate::{
    App, Collider, Collisions, Config, Event, PlayerCommand, PlayerCommands, SaveEvent, Saves,
    TickStats, TickUiEvents, Transform,
};

/// One tick's length, as a frame.
const TICK: Duration = Duration::from_nanos(16_666_667);
const MS: Duration = Duration::from_millis(1);

/// The time that `ticks` ticks stand for.
fn ticks_long(ticks: u64) -> Duration {
    Duration::from_nanos(ticks * 1_000_000_000 / 60)
}

/// The index of each tick that ran, and each frame.
#[derive(Default)]
struct Seen {
    ticks: Vec<u64>,
    frames: Vec<Frame>,
}

fn note_tick(world: &World, tick: &Tick) {
    world.resource_mut::<Seen>().ticks.push(tick.index);
}

fn note_frame(world: &World, frame: &Frame) {
    world.resource_mut::<Seen>().frames.push(*frame);
}

/// An app at `speed`, which notes its ticks and its frames.
fn app_at(speed: f32) -> App {
    App::new(Config::default())
        .insert_resource(SimSpeed(speed))
        .insert_resource(Seen::default())
        .add_fixed_system(FixedStage::Gameplay, "note_tick", note_tick)
        .add_frame_system(FrameStage::Ui, "note_frame", note_frame)
}

fn set_speed(app: &App, speed: f32) {
    app.world().resource_mut::<SimSpeed>().0 = speed;
}

/// How many ticks the last frame ran, and its lag.
fn ran(app: &App) -> (u32, Duration) {
    let world = app.world();
    (
        world.resource::<TickStats>().ticks,
        world.resource::<SimLag>().0,
    )
}

/// The indices of the ticks that ran since the last call.
fn ticks_seen(app: &App) -> Vec<u64> {
    std::mem::take(&mut app.world().resource_mut::<Seen>().ticks)
}

fn last_frame(app: &App) -> Frame {
    let seen = app.world().resource::<Seen>();
    *seen.frames.last().expect("a frame ran")
}

fn drawn_time(app: &App) -> Duration {
    app.world().resource::<RenderFrame>().time
}

// -- the speed --------------------------------------------------------------------

#[test]
fn a_new_app_runs_in_real_time_with_no_lag() {
    let app = App::new(Config::default());
    assert_eq!(*app.world().resource::<SimSpeed>(), SimSpeed(1.0));
    assert_eq!(*app.world().resource::<SimLag>(), SimLag(Duration::ZERO));
}

#[test]
fn the_same_frames_run_twice_the_ticks_at_2_and_none_at_0() {
    // Five seconds, in frames none of which holds more than 32 ticks here.
    let frames = [16, 7, 33, 100, 1, 43];
    assert_eq!(frames.iter().sum::<u32>(), 200);
    for (speed, expected) in [
        (0.0, 0),
        (0.25, 75),
        (0.5, 150),
        (1.0, 300),
        (2.0, 600),
        (3.0, 900),
        (4.0, 1_200),
    ] {
        let mut app = app_at(speed);
        for ms in frames.repeat(25) {
            app.update(ms * MS, &[]);
            assert_eq!(ran(&app).1, Duration::ZERO, "at {speed}, {ms} ms");
        }
        let ticks: Vec<u64> = (0..expected).collect();
        assert_eq!(ticks_seen(&app), ticks, "at {speed}");
        // What is drawn by the simulation's time follows the ticks.
        let off = drawn_time(&app).abs_diff(ticks_long(expected));
        assert!(off < Duration::from_micros(1), "at {speed}: {off:?} off");
    }
}

#[test]
fn at_0_the_frames_go_on_in_real_time_and_the_simulation_stands_still() {
    let mut app = app_at(1.0);
    // Two ticks, and 0.4 of one.
    app.update(40 * MS, &[]);
    assert_eq!(ticks_seen(&app), [0, 1]);
    let (alpha, time) = (last_frame(&app).alpha, drawn_time(&app));
    assert!((alpha - 0.4).abs() < 1e-6, "{alpha}");
    set_speed(&app, 0.0);
    for _ in 0..10 {
        app.update(40 * MS, &[]);
        assert_eq!(last_frame(&app), Frame { dt: 0.04, alpha });
        assert_eq!(drawn_time(&app), time);
        assert_eq!(ran(&app), (0, Duration::ZERO));
    }
    // It goes on from where it stood: 10 ms make the third tick.
    set_speed(&app, 1.0);
    app.update(10 * MS, &[]);
    assert_eq!(ticks_seen(&app), [2]);
    assert_eq!(last_frame(&app).alpha, 0.0);
}

#[test]
fn a_frame_s_dt_is_its_real_length_at_any_speed() {
    for speed in [0.0, 0.5, 1.0, 4.0, 100.0] {
        let mut app = app_at(speed);
        app.update(40 * MS, &[]);
        assert_eq!(last_frame(&app).dt, 0.04, "at {speed}");
        app.update(1_000 * MS, &[]);
        assert_eq!(last_frame(&app).dt, 0.25, "at {speed}, clamped");
    }
}

#[test]
fn a_new_speed_holds_from_the_next_frame() {
    let mut app = app_at(1.0).add_fixed_system(FixedStage::Gameplay, "hurry", |world, tick| {
        if tick.index == 0 {
            world.resource_mut::<SimSpeed>().0 = 2.0;
        }
    });
    app.update(50 * MS, &[]);
    assert_eq!(ticks_seen(&app), [0, 1, 2]);
    app.update(50 * MS, &[]);
    assert_eq!(ticks_seen(&app), [3, 4, 5, 6, 7, 8]);
}

/// What a tick sets the speed to, to stop the game.
struct Stop(f32);

#[test]
fn a_tick_that_stops_the_game_is_its_frame_s_last() {
    // A speed below 0, or one that is not a number, stops it as 0 does.
    for stop in [0.0, -1.0, f32::NAN] {
        let mut app = app_at(4.0).insert_resource(Stop(stop)).add_fixed_system(
            FixedStage::Gameplay,
            "stop",
            |world, tick| {
                if tick.index == 5 {
                    world.resource_mut::<SimSpeed>().0 = world.resource::<Stop>().0;
                }
            },
        );
        // 50 ms hold 12 ticks at 4, of which six run. The other six are
        // dropped because the game asked for it, not because it could not
        // keep up.
        app.update(50 * MS, &[]);
        assert_eq!(ran(&app), (6, Duration::ZERO), "at {stop}");
        app.update(50 * MS, &[]);
        assert_eq!(ran(&app), (0, Duration::ZERO), "at {stop}");
        // They never run: the next tick is one of the time since.
        set_speed(&app, 1.0);
        app.update(50 * MS, &[]);
        let ticks: Vec<u64> = (0..9).collect();
        assert_eq!(ticks_seen(&app), ticks, "after {stop}");
    }
}

#[test]
fn a_speed_below_0_or_not_a_number_counts_as_0() {
    for speed in [-0.0, -1.0, f32::NEG_INFINITY, f32::NAN] {
        let mut app = app_at(speed);
        for length in [50 * MS, 1_000 * MS] {
            app.update(length, &[]);
            assert_eq!(ran(&app), (0, Duration::ZERO), "at {speed}");
        }
        set_speed(&app, 1.0);
        app.update(50 * MS, &[]);
        assert_eq!(ticks_seen(&app), [0, 1, 2], "after {speed}");
    }
}

// -- the cap, and the lag ---------------------------------------------------------

#[test]
fn a_frame_runs_32_ticks_at_most_and_the_lag_is_the_time_of_the_rest() {
    // A frame of one tick's length holds as many ticks as the speed.
    for (speed, ticks, left_out) in [(31.0, 31, 0), (32.0, 32, 0), (33.0, 32, 1), (100.0, 32, 68)] {
        let mut app = app_at(speed);
        for _ in 0..3 {
            app.update(TICK, &[]);
            assert_eq!(ran(&app), (ticks, ticks_long(left_out)), "at {speed}");
        }
        // The ticks left out never run, and the lag is one frame's.
        let next = u64::from(ticks) * 3;
        assert_eq!(ticks_seen(&app), (0..next).collect::<Vec<u64>>());
        set_speed(&app, 1.0);
        app.update(TICK, &[]);
        assert_eq!(ran(&app), (1, Duration::ZERO), "after {speed}");
        assert_eq!(ticks_seen(&app), [next]);
    }
}

#[test]
fn a_stall_lags_by_what_a_quarter_second_cut_off_at_the_game_s_speed() {
    for (speed, ticks, lag) in [
        (0.0, 0, Duration::ZERO),
        // 7.5 ticks: the half is the next frame's.
        (0.5, 7, 375 * MS),
        (1.0, 15, 750 * MS),
        (2.0, 30, 1_500 * MS),
        // 60 ticks of the quarter second, less 32, and 3 s cut off.
        (4.0, 32, 3_000 * MS + ticks_long(28)),
    ] {
        let mut app = app_at(speed);
        app.update(1_000 * MS, &[]);
        assert_eq!(ran(&app), (ticks, lag), "at {speed}");
        // A frame of a quarter second is not cut.
        let mut app = app_at(speed.min(2.0));
        app.update(250 * MS, &[]);
        assert_eq!(ran(&app).1, Duration::ZERO, "at {speed}");
    }
}

#[test]
fn at_an_infinite_speed_each_frame_runs_the_most_ticks() {
    let mut app = app_at(f32::INFINITY);
    for _ in 0..3 {
        app.update(TICK, &[]);
        let (ticks, lag) = ran(&app);
        assert_eq!(ticks, MAX_TICKS_PER_FRAME);
        assert!(lag > Duration::from_secs(1_000_000), "{lag:?}");
    }
    app.update(1_000 * MS, &[]);
    assert_eq!(ran(&app), (32, Duration::MAX));
}

#[test]
fn the_ticks_that_a_loading_left_due_run_after_it_but_not_at_0() {
    // Three ticks are due, and none has run.
    let left = || {
        let mut clock = FixedClock::new(TICK_HZ, MAX_FRAME);
        clock.begin_frame(50 * MS);
        clock
    };
    let run = |mut clock: FixedClock| std::iter::from_fn(move || clock.consume_tick()).count();
    for (speed, expected, left_out) in [(0.0, 0, 0), (1.0, 6, 0), (10.0, 32, 1)] {
        let mut clock = left();
        let (_, lag) = begin_frame(&mut clock, 50 * MS, speed);
        assert_eq!(lag, SimLag(ticks_long(left_out)), "at {speed}");
        assert_eq!(run(clock), expected, "at {speed}");
    }
}

#[test]
fn a_time_scales_by_a_factor_and_never_overflows() {
    for (time, factor, expected) in [
        (3 * MS, 1.0, 3 * MS),
        (3 * MS, 2.0, 6 * MS),
        (3 * MS, 0.5, Duration::from_micros(1_500)),
        (3 * MS, 0.0, Duration::ZERO),
        (3 * MS, -1.0, Duration::ZERO),
        (3 * MS, f32::NAN, Duration::ZERO),
        (3 * MS, f32::INFINITY, Duration::MAX),
        (Duration::ZERO, f32::INFINITY, Duration::ZERO),
        (Duration::MAX, 1.0, Duration::MAX),
        (Duration::MAX, 2.0, Duration::MAX),
    ] {
        assert_eq!(scaled(time, factor), expected, "{time:?} at {factor}");
    }
}

// -- the game's states ------------------------------------------------------------

/// The lag that each frame's systems read.
#[derive(Default)]
struct Lags(Vec<Duration>);

#[test]
fn a_frame_s_systems_read_the_lag_of_their_own_frame() {
    let mut app = app_at(100.0)
        .insert_resource(Lags::default())
        .add_frame_system(FrameStage::Animate, "note_lag", |world, _| {
            let lag = world.resource::<SimLag>().0;
            world.resource_mut::<Lags>().0.push(lag);
        });
    // 300 ticks are due, of which 32 run; then three.
    app.update(50 * MS, &[]);
    set_speed(&app, 1.0);
    app.update(50 * MS, &[]);
    assert_eq!(
        app.world().resource::<Lags>().0,
        [ticks_long(268), Duration::ZERO]
    );
}

/// An app at `speed` in `state`.
fn in_state(state: GameState, speed: f32) -> App {
    app_at(speed).insert_resource(StateMachine::new(state))
}

#[test]
fn the_speed_scales_the_ticks_of_play_and_menus_tick_in_real_time() {
    for state in [GameState::Boot, GameState::InGame] {
        for (speed, ticks) in [(0.0, 0), (1.0, 3), (4.0, 12)] {
            let mut app = in_state(state.clone(), speed);
            app.update(50 * MS, &[]);
            assert_eq!(ran(&app), (ticks, Duration::ZERO), "{state} at {speed}");
        }
    }
    for state in [GameState::MainMenu, GameState::Paused] {
        for speed in [0.0, 1.0, 4.0, 100.0, f32::NAN] {
            let mut app = in_state(state.clone(), speed);
            app.update(50 * MS, &[]);
            assert_eq!(ran(&app), (3, Duration::ZERO), "{state} at {speed}");
            // A stall is a lag there too, of real time.
            app.update(1_000 * MS, &[]);
            assert_eq!(ran(&app), (15, 750 * MS), "{state} at {speed}");
        }
    }
}

#[test]
fn no_tick_runs_while_loading_and_it_is_no_lag() {
    let level = LevelId::new("nowhere");
    for speed in [0.0, 1.0, 100.0] {
        // The frame before it lags, which the loading's frames do not keep.
        let mut app = in_state(GameState::InGame, 100.0);
        app.update(50 * MS, &[]);
        assert_ne!(ran(&app).1, Duration::ZERO);
        set_speed(&app, speed);
        let loading = GameState::Loading(level.clone());
        app.world().resource_mut::<StateMachine>().set(loading);
        for length in [TICK, 1_000 * MS, TICK] {
            app.update(length, &[]);
            assert_eq!(ran(&app), (0, Duration::ZERO), "at {speed}");
        }
        assert_eq!(last_frame(&app).dt, TICK.as_secs_f32());
    }
}

#[test]
fn the_frame_that_ends_a_loading_runs_at_the_game_s_speed() {
    for (speed, ticks) in [(0.0, 0), (1.0, 3), (4.0, 12)] {
        let loading = GameState::Loading(LevelId::new("nowhere"));
        let mut app = in_state(loading, speed);
        app.update(50 * MS, &[]);
        assert_eq!(ran(&app), (0, Duration::ZERO), "at {speed}");
        // Asked for between two frames, so the next one starts in play.
        let play = GameState::InGame;
        app.world().resource_mut::<StateMachine>().set(play);
        app.update(50 * MS, &[]);
        assert_eq!(ran(&app), (ticks, Duration::ZERO), "at {speed}");
    }
}

#[test]
fn a_menu_opened_in_a_fast_frame_ticks_in_real_time_from_the_next() {
    let mut app = in_state(GameState::InGame, 4.0).add_fixed_system(
        FixedStage::Gameplay,
        "pause",
        |world, tick| {
            if tick.index == 2 {
                world.resource_mut::<StateMachine>().set(GameState::Paused);
            }
        },
    );
    app.update(50 * MS, &[]);
    assert_eq!(ran(&app), (12, Duration::ZERO));
    app.update(50 * MS, &[]);
    assert_eq!(ran(&app), (3, Duration::ZERO));
}

#[test]
fn a_menu_s_tick_that_goes_back_to_a_stopped_game_is_its_frame_s_last() {
    let mut app = in_state(GameState::Paused, 0.0).add_fixed_system(
        FixedStage::Gameplay,
        "resume",
        |world, tick| {
            if tick.index == 1 {
                world.resource_mut::<StateMachine>().set(GameState::InGame);
            }
        },
    );
    app.update(50 * MS, &[]);
    assert_eq!(ran(&app), (2, Duration::ZERO));
    app.update(50 * MS, &[]);
    assert_eq!(ran(&app), (0, Duration::ZERO));
}

// -- what waits for the next tick -------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fire;

impl ActionSet for Fire {
    const ALL: &'static [Self] = &[Fire];

    fn index(self) -> usize {
        0
    }

    fn name(self) -> &'static str {
        "fire"
    }

    fn kind(self) -> ActionKind {
        ActionKind::Button
    }
}

/// A command with nothing to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Launch;

impl PlayerCommand for Launch {
    fn encode(&self, _: &mut Vec<u8>) {}

    fn decode(bytes: &[u8]) -> Option<Self> {
        bytes.is_empty().then_some(Self)
    }
}

/// What each tick heard: a press of `Fire`, commands, and typed text.
#[derive(Default)]
struct Heard(Vec<(bool, usize, usize)>);

#[test]
fn what_the_player_does_at_0_waits_for_the_next_tick() {
    let mut map = ActionMap::<Fire>::new().expect("a valid set");
    map.bind(Fire, 0, Binding::Key(Key::Space)).expect("fits");
    let mut app = app_at(0.0)
        .add_actions(map)
        .add_player_commands::<Launch>()
        .insert_resource(Heard::default())
        .add_frame_system(FrameStage::Ui, "launch", |world, _| {
            let typed = |event: &UiEvent| matches!(event, UiEvent::Text('l'));
            if world.resource::<UiEvents>().events().iter().any(typed) {
                world.resource_mut::<PlayerCommands<Launch>>().send(Launch);
            }
        })
        .add_fixed_system(FixedStage::Gameplay, "hear", |world, _| {
            let fired = world.resource::<ActionState<Fire>>().just_pressed(Fire);
            let commands = world.resource::<PlayerCommands<Launch>>().iter().count();
            let typed = world.resource::<TickUiEvents>().events().len();
            world
                .resource_mut::<Heard>()
                .0
                .push((fired, commands, typed));
        });
    let space = |pressed| Event::Key {
        key: Key::Space,
        pressed,
        repeat: false,
    };
    // Pressed and let go while the game is stopped, in frames of their own.
    for events in [
        &[space(true)][..],
        &[],
        &[space(false)],
        &[Event::Text('l')],
    ] {
        app.update(TICK, events);
        assert_eq!(app.world().resource::<Heard>().0, []);
    }
    set_speed(&app, 1.0);
    app.update(TICK * 2, &[]);
    let heard = &app.world().resource::<Heard>().0;
    // The two keys' events and the letter, once.
    assert_eq!(*heard, [(true, 1, 3), (false, 0, 0)]);
}

/// A rock with a collider, spawned between frames.
fn spawn_rock(app: &mut App) -> Entity {
    app.world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(8.0, 8.0)))
        .with(Collider::solid(Shape::Circle { radius: 4.0 }))
        .id()
}

/// Whether queries of the world of colliders can meet `entity`.
fn has_collider(app: &App, entity: Entity) -> bool {
    app.world().resource::<Collisions>().index(entity).is_some()
}

#[test]
fn the_wheel_a_save_s_outcome_and_new_colliders_wait_for_the_next_tick() {
    let folder = std::env::temp_dir().join(format!("nadir-speed-{}", std::process::id()));
    let mut app = app_at(0.0);
    let rock = spawn_rock(&mut app);
    app.world().resource_mut::<Saves>().set_folder(&folder);
    app.world().resource_mut::<Saves>().save("quick");
    let told = |app: &App| {
        let events = app.world().resource::<Events<SaveEvent>>();
        events.tick_events().to_vec()
    };
    for _ in 0..3 {
        app.update(TICK, &[Event::MouseWheel(Vec2::new(0.0, 1.0))]);
        assert_eq!(told(&app), []);
        assert!(!has_collider(&app, rock));
        assert_eq!(app.world().resource::<Input>().wheel(), Vec2::ZERO);
    }
    // The file itself was written in the frame that asked.
    assert!(folder.join("quick.ksav").is_file());
    set_speed(&app, 1.0);
    app.update(TICK, &[]);
    let slot = "quick".to_string();
    assert_eq!(told(&app), [SaveEvent::Saved { slot }]);
    assert!(has_collider(&app, rock));
    let wheel = app.world().resource::<Input>().wheel();
    assert_eq!(wheel, Vec2::new(0.0, 3.0));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_level_that_stops_in_its_first_tick_has_its_colliders() {
    let mut app = app_at(1.0).add_fixed_system(FixedStage::Gameplay, "stop", |world, _| {
        world.resource_mut::<SimSpeed>().0 = 0.0;
    });
    let rock = spawn_rock(&mut app);
    app.update(50 * MS, &[]);
    assert_eq!(ran(&app), (1, Duration::ZERO));
    assert!(has_collider(&app, rock));
}
