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

//! The tests of the fast-forward: how its ticks are paced, where it begins
//! and ends, and what reaches it.
//! `crates/engine/tests/determinism.rs` checks that its ticks are the ones
//! played live.

use std::time::Instant;
use std::{fs, thread};

use nadir_core::time::{Frame, Tick};
use nadir_core::{Key, Vec2};
use nadir_ecs::{FixedStage, FrameStage};
use nadir_input::{
    ActionKind, ActionMap, ActionSet, ActionState, Binding, Input, UiEvent, UiEvents,
};
use nadir_platform::Event;
use nadir_render::RenderFrame;
use nadir_scene::{GameState, LevelId, Mode, Modes, Transition};

use super::*;
use crate::level::tests::app as level_app;
use crate::{
    App, Config, PlayerCommand, PlayerCommands, Saves, SimLag, SimSpeed, TickStats, TickUiEvents,
};

/// One tick's length, as a frame.
const TICK: Duration = Duration::from_nanos(16_666_667);
/// A frame in which three live ticks are due.
const THREE: Duration = Duration::from_millis(50);

/// What the game's systems saw: the index of each tick, and in each frame
/// whether a fast-forward ran, how far it was, and the frame.
#[derive(Default)]
struct Seen {
    ticks: Vec<u64>,
    frames: Vec<(bool, f32, Frame)>,
}

fn note_tick(world: &World, tick: &Tick) {
    world.resource_mut::<Seen>().ticks.push(tick.index);
}

fn note_frame(world: &World, frame: &Frame) {
    let forward = world.resource::<FastForward>();
    let seen = (forward.is_running(), forward.progress(), *frame);
    world.resource_mut::<Seen>().frames.push(seen);
}

/// `app`, which notes its ticks and its frames.
fn seen(app: App) -> App {
    app.insert_resource(Seen::default())
        .add_fixed_system(FixedStage::Gameplay, "note_tick", note_tick)
        .add_frame_system(FrameStage::Ui, "note_frame", note_frame)
}

/// An app in play that notes its ticks and its frames.
fn in_play() -> App {
    let machine = StateMachine::new(GameState::InGame);
    seen(App::new(Config::default()).insert_resource(machine))
}

/// The indices of the ticks that ran since the last call.
fn ticks_seen(app: &App) -> Vec<u64> {
    std::mem::take(&mut app.world().resource_mut::<Seen>().ticks)
}

/// The ticks that a frame of `length` runs.
fn ran(app: &mut App, length: Duration) -> u32 {
    app.update(length, &[]);
    app.world().resource::<TickStats>().ticks
}

/// The ticks that a frame of one tick runs, with these events in it.
fn ran_with(app: &mut App, events: &[Event]) -> u32 {
    app.update(TICK, events);
    app.world().resource::<TickStats>().ticks
}

/// Whether one runs or waits, and the ticks of it that have run.
fn state(app: &App) -> (bool, u64) {
    let forward = app.world().resource::<FastForward>();
    (forward.is_running(), forward.ticks_run())
}

fn go(world: &World, state: GameState) {
    world.resource_mut::<StateMachine>().set(state);
}

fn set_speed(world: &World, speed: f32) {
    world.resource_mut::<SimSpeed>().0 = speed;
}

nadir_scene::reflect_enum! {
    /// The modes of a game that has some.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Battle }
}

impl Mode for Scene {}

fn ask(world: &World, mode: Scene) {
    world.resource_mut::<Modes<Scene>>().set(mode);
}

// -- how it runs --------------------------------------------------------------------

#[test]
fn an_app_has_none_until_one_is_asked_for() {
    let app = App::new(Config::default());
    let forward = app.world().resource::<FastForward>();
    assert_eq!(*forward, FastForward::default());
    assert!(!forward.is_running());
    assert_eq!((forward.ticks(), forward.ticks_run()), (0, 0));
    assert_eq!(forward.progress(), 1.0);
}

#[test]
fn one_of_no_ticks_is_over_at_once() {
    let mut app = in_play();
    app.fast_forward(0, Duration::MAX);
    assert_eq!(state(&app), (false, 0));
    assert_eq!(app.world().resource::<FastForward>().progress(), 1.0);
    // The live ticks come as ever.
    assert_eq!(ran(&mut app, THREE), 3);
}

#[test]
fn with_a_budget_of_nothing_each_frame_runs_one_tick_and_no_live_one() {
    let mut app = in_play();
    assert_eq!(ran(&mut app, THREE), 3);
    app.fast_forward(5, Duration::ZERO);
    for run in 1..=5 {
        assert_eq!(ran(&mut app, THREE), 1);
        assert_eq!(state(&app), (run < 5, run));
        assert_eq!(app.world().resource::<SimLag>().0, Duration::ZERO);
    }
    // Real time goes on in the frame after the last.
    assert_eq!(ran(&mut app, THREE), 3);
    assert_eq!(ticks_seen(&app), (0..11).collect::<Vec<u64>>());
    assert_eq!(state(&app), (false, 5), "the count stays");
}

#[test]
fn a_budget_that_is_not_spent_runs_them_all_in_a_frame() {
    // Far more than the 32 live ticks a frame may run.
    for budget in [Duration::from_secs(600), Duration::MAX] {
        let mut app = in_play();
        app.fast_forward(1_000, budget);
        assert_eq!(ran(&mut app, Duration::ZERO), 1_000, "{budget:?}");
        assert_eq!(state(&app), (false, 1_000), "{budget:?}");
        assert_eq!(ran(&mut app, TICK), 1, "{budget:?}");
    }
}

#[test]
fn a_frame_starts_no_tick_once_its_budget_is_spent() {
    let slow = |_: &World, _: &Tick| thread::sleep(Duration::from_millis(2));
    let mut app = in_play().add_fixed_system(FixedStage::Gameplay, "slow", slow);
    let budget = Duration::from_millis(5);
    app.fast_forward(20, budget);
    let mut frames = Vec::new();
    while app.world().resource::<FastForward>().is_running() {
        let start = Instant::now();
        frames.push((ran(&mut app, TICK), start.elapsed()));
    }
    // After three ticks, 6 ms are gone; on a busy machine, sooner.
    assert!(
        frames.iter().all(|(ticks, _)| (1..=3).contains(ticks)),
        "{frames:?}"
    );
    assert_eq!(frames.iter().map(|(ticks, _)| ticks).sum::<u32>(), 20);
    // And none but the last ends before.
    let (_, spent) = frames.split_last().expect("a frame ran");
    assert!(spent.iter().all(|&(_, took)| took >= budget), "{frames:?}");
}

#[test]
fn the_part_of_a_tick_left_before_it_is_left_after_it() {
    let mut app = in_play();
    // A tick and a half.
    app.update(Duration::from_millis(25), &[]);
    let half = |app: &App| {
        let seen = app.world().resource::<Seen>();
        let (_, _, frame) = seen.frames.last().expect("a frame ran");
        assert!((frame.alpha - 0.5).abs() < 1e-6, "{}", frame.alpha);
        app.world().resource::<RenderFrame>().time
    };
    let before = half(&app);
    app.fast_forward(60, Duration::ZERO);
    for _ in 0..60 {
        app.update(THREE, &[]);
        half(&app);
    }
    // What is drawn by the simulation's time is a second on.
    let on = half(&app) - before;
    let second = Duration::from_secs(1);
    assert!(on.abs_diff(second) < Duration::from_micros(1), "{on:?}");
    // A little over half a tick makes the next.
    assert_eq!(ran(&mut app, Duration::from_millis(9)), 1);
}

#[test]
fn a_tick_that_pauses_the_game_takes_nothing_from_the_time_that_is_drawn() {
    let mut app = in_play().add_fixed_system(FixedStage::Gameplay, "pause", |world, tick| {
        if tick.index == 599 {
            go(world, GameState::Paused);
        }
    });
    app.fast_forward(1_000, Duration::MAX);
    assert_eq!(ran(&mut app, TICK), 600);
    // By it, a burst of particles that one of them asked for is long over,
    // and does not stand still under the pause.
    let time = |app: &App| app.world().resource::<RenderFrame>().time;
    let drawn = time(&app);
    let ten = Duration::from_secs(10);
    assert!(drawn.abs_diff(ten) < Duration::from_micros(1), "{drawn:?}");
    assert_eq!(ran(&mut app, THREE), 3);
    assert_eq!(time(&app), drawn);
}

#[test]
fn a_loading_screen_sees_it_rise_from_nothing_and_its_frames_take_real_time() {
    // The tick that asks for it is the last of a frame that holds three.
    let mut app = in_play().add_fixed_system(FixedStage::Gameplay, "ask", |world, tick| {
        if tick.index == 1 {
            let mut forward = world.resource_mut::<FastForward>();
            forward.start(4, Duration::ZERO);
        }
    });
    assert_eq!(ran(&mut app, THREE), 2);
    for _ in 0..5 {
        app.update(THREE, &[]);
    }
    let seen = app.world().resource::<Seen>();
    let screens: Vec<(bool, f32)> = seen.frames.iter().map(|&(on, at, _)| (on, at)).collect();
    assert_eq!(
        screens,
        [
            (true, 0.0),
            (true, 0.25),
            (true, 0.5),
            (true, 0.75),
            (false, 1.0),
            (false, 1.0),
        ]
    );
    assert!(seen.frames.iter().all(|&(_, _, frame)| frame.dt == 0.05));
    // The tick it left out is not made up: four of its own, then three.
    assert_eq!(seen.ticks, (0..9).collect::<Vec<u64>>());
}

#[test]
fn a_tick_s_systems_find_it_counted() {
    #[derive(Default)]
    struct Counts(Vec<(u64, bool)>);
    let count = |world: &World, _: &Tick| {
        let forward = world.resource::<FastForward>();
        let found = (forward.ticks_run(), forward.is_running());
        world.resource_mut::<Counts>().0.push(found);
    };
    let mut app = in_play()
        .insert_resource(Counts::default())
        .add_fixed_system(FixedStage::Input, "count", count);
    app.fast_forward(3, Duration::MAX);
    app.update(TICK, &[]);
    let counts = &app.world().resource::<Counts>().0;
    assert_eq!(*counts, [(1, true), (2, true), (3, true)]);
}

#[test]
fn one_that_its_own_tick_asks_for_takes_its_place() {
    let mut app = in_play().add_fixed_system(FixedStage::Gameplay, "again", |world, tick| {
        if tick.index == 2 {
            let mut forward = world.resource_mut::<FastForward>();
            forward.start(4, Duration::MAX);
        }
    });
    app.fast_forward(10, Duration::MAX);
    assert_eq!(ran(&mut app, TICK), 3);
    assert_eq!(state(&app), (true, 0));
    assert_eq!(app.world().resource::<FastForward>().ticks(), 4);
    assert_eq!(ran(&mut app, TICK), 4);
    assert_eq!(state(&app), (false, 4));
}

// -- where it ends ------------------------------------------------------------------

/// Something a game does while one runs.
type Change = fn(&World);

/// Each thing that ends one, and what has the game play again after it.
const ENDS: [(&str, Change, Change); 6] = [
    (
        "a speed of 0",
        |world| set_speed(world, 0.0),
        |world| set_speed(world, 1.0),
    ),
    (
        "a speed that is not a number",
        |world| set_speed(world, f32::NAN),
        |world| set_speed(world, 1.0),
    ),
    (
        "a pause",
        |world| go(world, GameState::Paused),
        |world| go(world, GameState::InGame),
    ),
    (
        "the main menu",
        |world| go(world, GameState::MainMenu),
        |world| go(world, GameState::InGame),
    ),
    (
        "another mode",
        |world| ask(world, Scene::Battle),
        |world| assert!(world.resource::<Modes<Scene>>().is(Scene::Battle)),
    ),
    (
        "its own `stop`",
        |world| world.resource_mut::<FastForward>().stop(),
        |_| {},
    ),
];

/// Checks that one that ran 3 of its 10 ticks is over, and that the rest
/// never run once `play` has the game play again.
#[track_caller]
fn assert_ended(app: &mut App, end: &str, play: Change) {
    assert_eq!(state(app), (false, 3), "{end}");
    let forward = app.world().resource::<FastForward>().clone();
    assert_eq!((forward.ticks(), forward.progress()), (10, 0.3), "{end}");
    play(app.world());
    ticks_seen(app);
    for _ in 0..10 {
        assert_eq!(ran(app, TICK), 1, "{end}");
    }
    assert_eq!(ticks_seen(app), (3..13).collect::<Vec<u64>>(), "{end}");
    assert_eq!(*app.world().resource::<FastForward>(), forward, "{end}");
}

#[test]
fn it_ends_with_the_tick_that_stops_the_game() {
    /// What the third tick does.
    struct Third(Change);
    for (end, stop, play) in ENDS {
        let third = |world: &World, tick: &Tick| {
            if tick.index == 2 {
                (world.resource::<Third>().0)(world);
            }
        };
        let mut app = in_play()
            .add_mode(Scene::Map)
            .insert_resource(Third(stop))
            .add_fixed_system(FixedStage::Gameplay, "third", third);
        app.fast_forward(10, Duration::MAX);
        assert_eq!(ran(&mut app, TICK), 3, "{end}");
        assert_ended(&mut app, end, play);
    }
}

#[test]
fn it_ends_where_a_frame_stops_the_game() {
    for (end, stop, play) in ENDS {
        let mut app = in_play().add_mode(Scene::Map);
        app.fast_forward(10, Duration::ZERO);
        for _ in 0..3 {
            assert_eq!(ran(&mut app, TICK), 1, "{end}");
        }
        assert_eq!(state(&app), (true, 3), "{end}");
        // As a frame system or an event of the window's would.
        stop(app.world());
        app.update(Duration::ZERO, &[]);
        assert_ended(&mut app, end, play);
    }
}

#[test]
fn it_ends_as_its_state_is_left_though_the_game_comes_straight_back() {
    // A frame opens the pause menu, which closes at once.
    let mut app = in_play()
        .add_frame_system(FrameStage::Ui, "open", |world, _| {
            let forward = world.resource::<FastForward>();
            if forward.is_running() && forward.ticks_run() == 3 {
                go(world, GameState::Paused);
            }
        })
        .on_enter(StateKind::Paused, "close", |world, _| {
            go(world, GameState::InGame);
        });
    app.fast_forward(10, Duration::ZERO);
    for _ in 0..3 {
        assert_eq!(ran(&mut app, TICK), 1);
    }
    let world = app.world();
    assert!(world.resource::<StateMachine>().is(StateKind::InGame));
    assert_ended(&mut app, "a pause that is over at once", |_| {});
}

#[test]
fn a_change_to_the_mode_it_runs_in_does_not_end_it() {
    let mut app = in_play().add_mode(Scene::Map).add_fixed_system(
        FixedStage::Gameplay,
        "ask_for_the_map",
        |world, _| ask(world, Scene::Map),
    );
    app.fast_forward(10, Duration::MAX);
    assert_eq!(ran(&mut app, TICK), 10);
    assert_eq!(state(&app), (false, 10));
}

#[test]
fn one_asked_for_along_with_a_mode_or_as_it_is_entered_runs_in_it() {
    fn four_more(world: &World) {
        let mut forward = world.resource_mut::<FastForward>();
        forward.start(4, Duration::MAX);
    }
    for by_the_tick in [true, false] {
        // Who starts it: the tick that asks for the battle, or the battle's
        // enter system.
        struct ByTheTick(bool);
        let mut app = in_play()
            .insert_resource(ByTheTick(by_the_tick))
            .add_mode(Scene::Map)
            .add_fixed_system(FixedStage::Gameplay, "meet", |world, tick| {
                if tick.index == 2 {
                    ask(world, Scene::Battle);
                    if world.resource::<ByTheTick>().0 {
                        four_more(world);
                    }
                }
            })
            .on_enter_mode(Scene::Battle, "set_up", |world, _| {
                if !world.resource::<ByTheTick>().0 {
                    four_more(world);
                }
            });
        app.fast_forward(10, Duration::MAX);
        assert_eq!(ran(&mut app, TICK), 3, "by the tick: {by_the_tick}");
        assert_eq!(state(&app), (true, 0), "by the tick: {by_the_tick}");
        assert!(app.world().resource::<Modes<Scene>>().is(Scene::Battle));
        assert_eq!(ran(&mut app, TICK), 4, "by the tick: {by_the_tick}");
        assert_eq!(state(&app), (false, 4), "by the tick: {by_the_tick}");
    }
}

/// Starts one of ten ticks as a level comes into play, as a new game would.
fn new_game(world: &World, transition: &Transition) {
    if matches!(transition.from, Some(GameState::Loading(_))) {
        let mut forward = world.resource_mut::<FastForward>();
        forward.start(10, Duration::ZERO);
    }
}

#[test]
fn a_save_that_is_loaded_goes_on_from_where_it_was() {
    let name = format!("nadir-fast-forward-{}", std::process::id());
    let folder = std::env::temp_dir().join(name);
    let _ = fs::remove_dir_all(&folder);
    // Restored in place, or once its level has loaded again.
    for (level, last) in [(None, (false, 4)), (Some("meadow"), (false, 0))] {
        let mut app = seen(level_app(true))
            .insert_resource(StateMachine::new(GameState::InGame))
            .on_enter(StateKind::InGame, "new_game", new_game);
        if let Some(level) = level {
            app.load_level(level).expect("the level");
        }
        app.world().resource_mut::<Saves>().set_folder(&folder);
        app.world().resource_mut::<Saves>().save("one");
        assert_eq!(ran(&mut app, TICK), 1);
        app.fast_forward(10, Duration::ZERO);
        for _ in 0..3 {
            assert_eq!(ran(&mut app, TICK), 1);
        }
        assert_eq!(state(&app), (true, 3), "{level:?}");
        // Asked for between two frames, it is loaded after the next tick.
        app.world().resource_mut::<Saves>().load("one");
        assert_eq!(ran(&mut app, TICK), 1, "{level:?}");
        while !app.world().resource::<StateMachine>().is(StateKind::InGame) {
            app.update(Duration::ZERO, &[]);
        }
        assert_eq!(state(&app), last, "{level:?}");
        assert_eq!(app.world().resource::<FastForward>().ticks(), 10);
        assert_eq!(ran(&mut app, THREE), 3, "{level:?}: live ones");
        assert_eq!(state(&app), last, "{level:?}");
    }
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn it_ends_as_boot_gives_way_to_play() {
    let mut app = seen(App::new(Config::default()));
    app.fast_forward(10, Duration::ZERO);
    assert_eq!(ran(&mut app, THREE), 1);
    go(app.world(), GameState::InGame);
    assert_eq!(ran(&mut app, THREE), 3, "live ones");
    assert_eq!(state(&app), (false, 1));
}

#[test]
fn a_loading_ends_it_too() {
    let mut app = seen(level_app(true)).insert_resource(StateMachine::new(GameState::InGame));
    app.fast_forward(10, Duration::ZERO);
    assert_eq!(ran(&mut app, TICK), 1);
    go(app.world(), GameState::Loading(LevelId::new("meadow")));
    assert_eq!(ran(&mut app, TICK), 0);
    assert_eq!(state(&app), (false, 1));
}

// -- where it waits -----------------------------------------------------------------

#[test]
fn it_waits_until_the_game_plays() {
    let starts: [(&str, GameState, f32, u32); 4] = [
        // In a menu, the live ticks come in real time.
        ("the main menu", GameState::MainMenu, 1.0, 3),
        ("a pause", GameState::Paused, 1.0, 3),
        ("a speed of 0", GameState::InGame, 0.0, 0),
        ("a speed below 0", GameState::Boot, -1.0, 0),
    ];
    for (wait, start, speed, live) in starts {
        let mut app = in_play().insert_resource(StateMachine::new(start.clone()));
        set_speed(app.world(), speed);
        app.fast_forward(100, Duration::MAX);
        for _ in 0..3 {
            assert_eq!(ran(&mut app, THREE), live, "{wait}");
            assert_eq!(state(&app), (true, 0), "{wait}");
        }
        set_speed(app.world(), 1.0);
        if !matches!(start, GameState::InGame | GameState::Boot) {
            go(app.world(), GameState::InGame);
        }
        assert_eq!(ran(&mut app, THREE), 100, "{wait}");
        assert_eq!(state(&app), (false, 100), "{wait}");
    }
}

#[test]
fn one_asked_for_as_a_level_is_begins_once_it_has_loaded() {
    let mut app = seen(level_app(true)).insert_resource(StateMachine::new(GameState::MainMenu));
    app.update(TICK, &[]);
    // As a menu's button for a new game would.
    app.fast_forward(100, Duration::MAX);
    go(app.world(), GameState::Loading(LevelId::new("meadow")));
    assert_eq!(ran(&mut app, TICK), 0, "on the loading screen");
    assert_eq!(state(&app), (true, 0));
    assert_eq!(ran(&mut app, TICK), 100);
    let world = app.world();
    assert!(world.resource::<StateMachine>().is(StateKind::InGame));
    assert_eq!(state(&app), (false, 100));
}

#[test]
fn one_that_a_new_game_starts_goes_on_as_its_first_mode_is_entered() {
    let mut app = seen(level_app(true))
        .insert_resource(StateMachine::new(GameState::Loading(LevelId::new(
            "meadow",
        ))))
        .add_mode(Scene::Map)
        .on_enter(StateKind::InGame, "new_game", new_game);
    assert_eq!(ran(&mut app, TICK), 0);
    for run in 1..=10 {
        assert_eq!(ran(&mut app, TICK), 1);
        assert_eq!(state(&app), (run < 10, run));
    }
    assert!(app.world().resource::<Modes<Scene>>().in_play());
}

#[test]
fn the_ticks_that_were_due_as_a_level_was_asked_for_never_run() {
    // The first of three due, a menu's, asks for both.
    let mut app = seen(level_app(true))
        .insert_resource(StateMachine::new(GameState::MainMenu))
        .add_fixed_system(FixedStage::Gameplay, "new_game", |world, tick| {
            if tick.index == 0 {
                go(world, GameState::Loading(LevelId::new("meadow")));
                let mut forward = world.resource_mut::<FastForward>();
                forward.start(100, Duration::MAX);
            }
        });
    assert_eq!(ran(&mut app, THREE), 1);
    assert_eq!(ran(&mut app, TICK), 100);
    let seen = app.world().resource::<Seen>();
    let (_, _, frame) = seen.frames.last().expect("a frame ran");
    assert!(frame.alpha < 1.0, "{}", frame.alpha);
    drop(seen);
    assert_eq!(ran(&mut app, TICK), 1);
}

#[test]
fn a_game_without_states_runs_one_in_boot() {
    let mut app = seen(App::new(Config::default()));
    app.fast_forward(100, Duration::MAX);
    assert_eq!(ran(&mut app, TICK), 100);
}

#[test]
fn a_game_s_speed_above_0_does_not_change_its_pace() {
    for speed in [0.01, 4.0, f32::INFINITY] {
        let mut app = in_play();
        set_speed(app.world(), speed);
        app.fast_forward(5, Duration::ZERO);
        for run in 1..=5 {
            assert_eq!(ran(&mut app, THREE), 1, "at {speed}");
            assert_eq!(app.world().resource::<SimLag>().0, Duration::ZERO);
            assert_eq!(state(&app), (run < 5, run), "at {speed}");
        }
    }
}

// -- what reaches it ----------------------------------------------------------------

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

/// What a tick reads of the player: whether `Fire` is held, just pressed or
/// just released, the wheel's turn, and how many events a UI has.
type Read = (bool, bool, bool, f32, usize);

/// What each tick read since the last call of [`heard`].
#[derive(Default)]
struct Heard(Vec<Read>);

const NOTHING: Read = (false, false, false, 0.0, 0);

fn heard(app: &App) -> Vec<Read> {
    std::mem::take(&mut app.world().resource_mut::<Heard>().0)
}

fn space(pressed: bool) -> Event {
    Event::Key {
        key: Key::Space,
        pressed,
        repeat: false,
    }
}

/// An app in play whose ticks note what they read of the player.
fn listening() -> App {
    let mut map = ActionMap::<Fire>::new().expect("a valid set");
    map.bind(Fire, 0, Binding::Key(Key::Space)).expect("fits");
    in_play()
        .add_actions(map)
        .insert_resource(Heard::default())
        .add_fixed_system(FixedStage::Gameplay, "hear", |world, _| {
            let fire = world.resource::<ActionState<Fire>>();
            let read = (
                fire.pressed(Fire),
                fire.just_pressed(Fire),
                fire.just_released(Fire),
                world.resource::<Input>().wheel().y,
                world.resource::<TickUiEvents>().events().len(),
            );
            world.resource_mut::<Heard>().0.push(read);
        })
}

#[test]
fn what_the_player_does_meanwhile_reaches_none_of_its_ticks_nor_the_one_after() {
    let mut app = listening();
    let wheel = Event::MouseWheel(Vec2::new(0.0, 1.0));
    app.update(TICK, &[space(true), wheel]);
    assert_eq!(heard(&app), [(true, true, false, 1.0, 2)]);
    // Held as it begins, and let go, pressed and typed at its first frame.
    app.fast_forward(4, Duration::ZERO);
    let busy = [
        space(false),
        space(true),
        wheel,
        Event::Text('x'),
        space(false),
    ];
    for events in [&busy[..], &[], &[space(true)], &[wheel, Event::Text('y')]] {
        app.update(THREE, events);
        assert_eq!(heard(&app), [NOTHING]);
        // A loading screen has them all the same.
        let ui = app.world().resource::<UiEvents>().events().len();
        assert_eq!(ui, events.len());
    }
    assert_eq!(state(&app), (false, 4));
    // The key is still down: held, though not just pressed.
    app.update(THREE, &[]);
    assert_eq!(heard(&app), [(true, false, false, 0.0, 0); 3]);
    app.update(TICK, &[space(false)]);
    assert_eq!(heard(&app), [(false, false, true, 0.0, 1)]);
}

/// A choice that a loading screen offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick(u8);

impl PlayerCommand for Pick {
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(self.0);
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        bytes.first().map(|&choice| Pick(choice))
    }
}

#[test]
fn a_command_that_a_frame_system_sends_reaches_its_next_tick() {
    /// The ticks that found a command, and which.
    #[derive(Default)]
    struct Picked(Vec<(u64, Pick)>);
    let mut app = in_play()
        .add_player_commands::<Pick>()
        .insert_resource(Picked::default())
        .add_frame_system(FrameStage::Ui, "offer", |world, _| {
            for event in world.resource::<UiEvents>().events() {
                if let UiEvent::Text('1') = event {
                    let mut commands = world.resource_mut::<PlayerCommands<Pick>>();
                    commands.send(Pick(1));
                }
            }
        })
        .add_fixed_system(FixedStage::Gameplay, "pick", |world, tick| {
            for &pick in world.resource::<PlayerCommands<Pick>>().iter() {
                let mut picked = world.resource_mut::<Picked>();
                picked.0.push((tick.index, pick));
            }
        });
    app.fast_forward(5, Duration::ZERO);
    for events in [&[][..], &[Event::Text('1')], &[], &[], &[]] {
        assert_eq!(ran_with(&mut app, events), 1);
    }
    assert_eq!(state(&app), (false, 5));
    assert_eq!(app.world().resource::<Picked>().0, [(2, Pick(1))]);
}

#[test]
fn a_loading_screen_may_end_it_at_a_key() {
    let mut app = listening().add_frame_system(FrameStage::Ui, "cancel", |world, _| {
        let escape = |event: &UiEvent| {
            matches!(
                event,
                UiEvent::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                }
            )
        };
        if world.resource::<UiEvents>().events().iter().any(escape) {
            world.resource_mut::<FastForward>().stop();
        }
    });
    app.fast_forward(1_000, Duration::ZERO);
    app.update(TICK, &[]);
    assert_eq!(state(&app), (true, 1));
    let escape = Event::Key {
        key: Key::Escape,
        pressed: true,
        repeat: false,
    };
    app.update(TICK, &[escape]);
    assert_eq!(state(&app), (false, 2));
}

#[cfg(feature = "dev")]
#[test]
fn f5_holds_it_and_f6_runs_its_next_tick() {
    let mut app = listening();
    let tap = |key: Key| {
        [true, false].map(|pressed| Event::Key {
            key,
            pressed,
            repeat: false,
        })
    };
    app.fast_forward(4, Duration::ZERO);
    app.update(THREE, &[]);
    app.update(THREE, &tap(Key::F5));
    for _ in 0..3 {
        app.update(THREE, &[]);
    }
    assert_eq!(state(&app), (true, 1));
    app.update(THREE, &[space(true)]);
    app.update(THREE, &tap(Key::F6));
    assert_eq!(state(&app), (true, 2));
    // Two steps in a frame run two, though the budget is of nothing.
    app.update(THREE, &[tap(Key::F6), tap(Key::F6)].concat());
    assert_eq!(state(&app), (false, 4));
    assert_eq!(heard(&app), [NOTHING; 4]);
    // Then a live one.
    app.update(THREE, &tap(Key::F6));
    assert_eq!(state(&app), (false, 4));
    assert_eq!(ticks_seen(&app), [0, 1, 2, 3, 4]);
    // F5 lets the game go on, and F7's pace is none of a fast-forward's.
    app.update(THREE, &tap(Key::F5));
    app.fast_forward(3, Duration::ZERO);
    ticks_seen(&app);
    app.update(THREE, &tap(Key::F7));
    app.update(THREE, &[]);
    assert_eq!(ticks_seen(&app).len(), 2);
    assert_eq!(state(&app), (true, 2));
}
