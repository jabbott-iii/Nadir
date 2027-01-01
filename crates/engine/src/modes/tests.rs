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

//! The tests of a game's own modes in the main loop: where a play's modes
//! begin and end among the game's states, the ticks and the frames that a
//! mode gets, the mode that a play starts in, and the saves that keep one.
//! What a change of mode does to a fast-forward and to the sound is tested
//! beside those, and `crates/engine/tests/modes.rs` checks that a replay
//! meets the same modes.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, process};

use nadir_core::log;
use nadir_ecs::{Access, Component, FixedStage, FrameStage};
use nadir_scene::{LevelId, ModeChange, ReflectEnum, SaveId, SaveIds, TypeRegistry};

use super::*;
use crate::level::tests::app as level_app;
use crate::{App, Config, CurrentLevel, Group, Groups, Parent, TickStats};

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// Six ticks in one frame, in two, in one for each, and with frames of none
/// among them.
const PACINGS: [&[u32]; 5] = [&[6], &[2, 4], &[4, 2], &[1; 6], &[0, 0, 1, 0, 3, 2]];

nadir_scene::reflect_enum! {
    /// What the player of the tests' game does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Battle, Dock }
}

impl Mode for Scene {}

/// What ran, in order, as `name: the state, the mode`.
#[derive(Default)]
struct Log(Vec<String>);

fn note(world: &World, name: &str) {
    let state = world.resource::<StateMachine>().state().to_string();
    let mode = mode(world);
    world
        .resource_mut::<Log>()
        .0
        .push(format!("{name}: {state}, {mode:?}"));
}

/// What was noted since this was last asked.
fn log_of(app: &App) -> Vec<String> {
    std::mem::take(&mut app.world().resource_mut::<Log>().0)
}

fn mode(world: &World) -> Scene {
    world.resource::<Modes<Scene>>().mode()
}

fn modes(app: &App) -> Modes<Scene> {
    *app.world().resource::<Modes<Scene>>()
}

fn ask(world: &World, next: Scene) {
    world.resource_mut::<Modes<Scene>>().set(next);
}

fn go(world: &World, next: GameState) {
    world.resource_mut::<StateMachine>().set(next);
}

fn loading(level: &str) -> GameState {
    GameState::Loading(LevelId::new(level))
}

/// The level that the world holds, and the mode.
fn place(app: &App) -> (Option<String>, Scene) {
    let level = app.world().resource::<CurrentLevel>();
    (level.name().map(str::to_string), modes(app).mode())
}

fn at(level: &str, mode: Scene) -> (Option<String>, Scene) {
    (Some(level.to_string()), mode)
}

/// What the next tick of a game asks for: a resource.
struct Next(Option<fn(&World)>);

/// `app`, whose ticks ask for what [`next_tick`] says.
fn that_asks(app: App) -> App {
    app.insert_resource(Next(None))
        .add_fixed_system(FixedStage::Input, "ask", |world, _| {
            let asks = world.resource_mut::<Next>().0.take();
            if let Some(asks) = asks {
                asks(world);
            }
        })
}

/// Runs a frame of one tick, which asks for what `asks` does.
fn next_tick(app: &mut App, asks: fn(&World)) {
    app.world().resource_mut::<Next>().0 = Some(asks);
    app.update(TICK, &[]);
}

/// What was noted of the modes alone since this was last asked.
fn log_of_modes(app: &App) -> Vec<String> {
    let mut noted = log_of(app);
    noted.retain(|line| line.contains(" mode "));
    noted
}

/// `app`, which starts in `state`, with the modes of [`Scene`] from the map
/// on, and which notes each of its states' and modes' enter and exit
/// systems.
fn noted(app: App, state: GameState) -> App {
    let mut app = app
        .insert_resource(Log::default())
        .insert_resource(StateMachine::new(state))
        .add_mode(Scene::Map);
    for kind in StateKind::ALL {
        app = app
            .on_enter(kind, "enter_state", |world, _| note(world, "enter state"))
            .on_exit(kind, "exit_state", |world, _| note(world, "exit state"));
    }
    for &mode in Scene::ALL {
        app = app
            .on_enter_mode(mode, "enter_mode", |world, change| {
                let save = if change.restored { " of a save" } else { "" };
                note(world, &format!("enter mode{save} from {:?}", change.from));
            })
            .on_exit_mode(mode, "exit_mode", |world, change| {
                note(world, &format!("exit mode to {:?}", change.to));
            });
    }
    app
}

/// A game in play, in `mode`, that notes as [`noted`] does, and has noted
/// nothing yet.
fn in_mode(mode: Scene) -> App {
    let mut app = noted(App::new(Config::default()), GameState::InGame);
    ask(app.world(), mode);
    app.update(TICK, &[]);
    assert!(modes(&app).in_play() && modes(&app).is(mode));
    log_of(&app);
    app
}

/// Runs frames of as many ticks as `frames` says.
fn run(app: &mut App, frames: &[u32]) {
    for &ticks in frames {
        app.update(TICK * ticks, &[]);
        assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
    }
}

/// Runs frames of one tick until the game is in [`GameState::InGame`].
fn play(app: &mut App) {
    for _ in 0..8 {
        app.update(TICK, &[]);
        let world = app.world();
        if world.resource::<StateMachine>().is(StateKind::InGame)
            && world.resource::<Saves>().loading().is_none()
        {
            return;
        }
    }
    panic!("the game did not get to InGame");
}

// -- among the states ----------------------------------------------------------

#[test]
fn a_play_enters_its_mode_after_its_state_and_leaves_it_before() {
    let mut app = noted(App::new(Config::default()), GameState::MainMenu);
    app.update(TICK, &[]);
    assert_eq!(log_of(&app), ["enter state: MainMenu, Map"]);
    let mut to = |next: GameState| {
        go(app.world(), next);
        app.update(TICK, &[]);
        log_of(&app)
    };
    assert_eq!(
        to(GameState::InGame),
        [
            "exit state: MainMenu, Map",
            "enter state: InGame, Map",
            "enter mode from None: InGame, Map",
        ]
    );
    // A pause is a part of the play.
    assert_eq!(
        to(GameState::Paused),
        ["exit state: InGame, Map", "enter state: Paused, Map"]
    );
    assert_eq!(
        to(GameState::InGame),
        ["exit state: Paused, Map", "enter state: InGame, Map"]
    );
    assert_eq!(
        to(GameState::MainMenu),
        [
            "exit mode to None: InGame, Map",
            "exit state: InGame, Map",
            "enter state: MainMenu, Map",
        ]
    );
}

#[test]
fn a_mode_changes_between_the_ticks_of_one_frame() {
    let mut app = noted(App::new(Config::default()), GameState::InGame);
    for &mode in Scene::ALL {
        app = app
            .add_fixed_system_in_mode(mode, FixedStage::Cleanup, "tick", |world, tick| {
                note(world, &format!("tick {}", tick.index));
            })
            .add_frame_system_in_mode(mode, FrameStage::Ui, "frame", |world, _| {
                note(world, "frame");
            });
    }
    // The second tick asks, and runs to its end on the map.
    let mut app =
        app.add_fixed_system_in_mode(Scene::Map, FixedStage::Input, "meet", |world, tick| {
            if tick.index == 1 {
                ask(world, Scene::Battle);
            }
        });
    app.update(TICK * 4, &[]);
    assert_eq!(app.world().resource::<TickStats>().ticks, 4);
    assert_eq!(
        log_of(&app),
        [
            "enter state: InGame, Map",
            "enter mode from None: InGame, Map",
            "tick 0: InGame, Map",
            "tick 1: InGame, Map",
            "exit mode to Some(Battle): InGame, Map",
            "enter mode from Some(Map): InGame, Battle",
            "tick 2: InGame, Battle",
            "tick 3: InGame, Battle",
            "frame: InGame, Battle",
        ]
    );
}

#[test]
fn a_mode_that_a_frame_asks_for_comes_before_the_next_tick() {
    let mut app = in_mode(Scene::Map)
        .add_fixed_system(FixedStage::Cleanup, "tick", |world, _| note(world, "tick"))
        .add_frame_system(FrameStage::Ui, "click", |world, _| {
            ask(world, Scene::Battle);
        });
    for _ in 0..2 {
        app.update(TICK, &[]);
    }
    assert_eq!(
        log_of(&app),
        [
            "tick: InGame, Map",
            "exit mode to Some(Battle): InGame, Map",
            "enter mode from Some(Map): InGame, Battle",
            "tick: InGame, Battle",
        ]
    );
}

#[test]
fn a_pause_stops_the_ticks_of_a_mode_and_not_its_frames() {
    let mut app = in_mode(Scene::Battle);
    for &mode in Scene::ALL {
        app = app
            .add_fixed_system_in_mode(mode, FixedStage::Gameplay, "tick", |world, _| {
                note(world, "tick");
            })
            .add_frame_system_in_mode(mode, FrameStage::Ui, "frame", |world, _| {
                note(world, "frame");
            });
    }
    app.update(TICK, &[]);
    assert_eq!(
        log_of(&app),
        ["tick: InGame, Battle", "frame: InGame, Battle"]
    );

    go(app.world(), GameState::Paused);
    for _ in 0..2 {
        app.update(TICK, &[]);
        // The ticks come, for the pause menu, and are none of the mode's.
        assert_eq!(app.world().resource::<TickStats>().ticks, 1);
    }
    assert_eq!(
        log_of(&app),
        [
            "exit state: InGame, Battle",
            "enter state: Paused, Battle",
            "frame: Paused, Battle",
            "frame: Paused, Battle",
        ]
    );

    go(app.world(), GameState::MainMenu);
    app.update(TICK, &[]);
    assert_eq!(
        log_of(&app),
        [
            "exit mode to None: Paused, Battle",
            "exit state: Paused, Map",
            "enter state: MainMenu, Map",
        ],
        "out of play, neither runs"
    );
}

// -- changes that ask for another ----------------------------------------------

#[test]
fn a_change_that_the_systems_of_another_ask_for_comes_before_the_next_tick() {
    for frames in PACINGS {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_mode(Scene::Map)
            // The first play goes on into the dock, and a battle back to the
            // map.
            .on_enter_mode(Scene::Map, "begin", |world, change| {
                if change.from.is_none() {
                    ask(world, Scene::Dock);
                }
            })
            .on_enter_mode(Scene::Battle, "flee", |world, _| ask(world, Scene::Map))
            .add_fixed_system(FixedStage::Gameplay, "tick", |world, tick| {
                note(world, &format!("tick {}", tick.index));
                match tick.index {
                    1 | 3 => ask(world, Scene::Battle),
                    2 => ask(world, Scene::Dock),
                    _ => {}
                }
            });
        run(&mut app, frames);
        assert_eq!(
            log_of(&app),
            [
                "tick 0: InGame, Dock",
                "tick 1: InGame, Dock",
                "tick 2: InGame, Map",
                "tick 3: InGame, Dock",
                "tick 4: InGame, Map",
                "tick 5: InGame, Map",
            ],
            "{frames:?}"
        );
    }
}

#[test]
fn a_state_that_the_systems_of_a_mode_ask_for_comes_before_the_next_tick() {
    for frames in PACINGS {
        let mut app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_mode(Scene::Map)
            // A battle waits for its orders, and the game is over after it.
            .on_enter_mode(Scene::Battle, "orders", |world, _| {
                go(world, GameState::Paused);
            })
            .on_exit_mode(Scene::Battle, "game_over", |world, _| {
                go(world, GameState::MainMenu);
            })
            .add_fixed_system(FixedStage::Gameplay, "tick", |world, tick| {
                note(world, &format!("tick {}", tick.index));
                match tick.index {
                    1 => ask(world, Scene::Battle),
                    2 | 4 => go(world, GameState::InGame),
                    3 => ask(world, Scene::Dock),
                    _ => {}
                }
            });
        run(&mut app, frames);
        assert_eq!(
            log_of(&app),
            [
                "tick 0: InGame, Map",
                "tick 1: InGame, Map",
                "tick 2: Paused, Battle",
                "tick 3: InGame, Battle",
                "tick 4: MainMenu, Map",
                "tick 5: InGame, Map",
            ],
            "{frames:?}"
        );
    }
}

#[test]
fn what_a_system_asks_for_together_comes_as_after_a_tick() {
    // The save, which keeps the change, then the state, then the mode.
    let app = in_mode(Scene::Map).on_enter_mode(Scene::Battle, "all", |world, _| {
        ask(world, Scene::Dock);
        go(world, GameState::Paused);
        world.resource_mut::<Saves>().save("slot1");
    });
    let (mut app, folder) = with_saves(app, "together");
    ask(app.world(), Scene::Battle);
    app.update(TICK, &[]);
    let mut noted = log_of(&app);
    noted.retain(|line| !line.starts_with("with"));
    assert_eq!(
        noted,
        [
            "exit mode to Some(Battle): InGame, Map",
            "enter mode from Some(Map): InGame, Battle",
            "exit state: InGame, Battle",
            "enter state: Paused, Battle",
            "exit mode to Some(Dock): Paused, Battle",
            "enter mode from Some(Battle): Paused, Dock",
        ]
    );
    assert_eq!(kept(&folder, "slot1"), (0, "Battle".into(), "Dock".into()));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn systems_that_ask_for_each_other_hold_the_game_up_for_32_changes_and_warn() {
    /// What a circle is called, and the systems that make it.
    type Circle = (&'static str, fn(App) -> App);

    /// The rounds of a circle, and the warnings since the log's record
    /// `next`: a resource.
    struct Rounds {
        ran: usize,
        warned: usize,
        next: u64,
    }
    /// Counts a round, and the warnings so far, before the log drops them.
    fn round(world: &World) {
        let rounds = &mut *world.resource_mut::<Rounds>();
        rounds.ran += 1;
        rounds.next = log::since(rounds.next, |record| {
            if record.contains("32 times in a row: do two of them ask for each other?") {
                rounds.warned += 1;
            }
        });
    }
    let circles: [Circle; 4] = [
        ("two modes", |app| {
            app.on_enter_mode(Scene::Map, "to_dock", |world, _| {
                round(world);
                ask(world, Scene::Dock);
            })
            .on_enter_mode(Scene::Dock, "to_map", |world, _| {
                round(world);
                ask(world, Scene::Map);
            })
        }),
        ("two states", |app| {
            app.on_enter(StateKind::InGame, "pause", |world, _| {
                round(world);
                go(world, GameState::Paused);
            })
            .on_enter(StateKind::Paused, "go_on", |world, _| {
                round(world);
                go(world, GameState::InGame);
            })
        }),
        ("a mode and a state", |app| {
            app.on_enter_mode(Scene::Map, "quit", |world, _| {
                round(world);
                go(world, GameState::MainMenu);
            })
            .on_enter(StateKind::MainMenu, "play", |world, _| {
                round(world);
                go(world, GameState::InGame);
            })
        }),
        ("a mode and the save made in it", |app| {
            app.on_enter_mode(Scene::Map, "again", |world, _| {
                round(world);
                load_slot(world);
            })
        }),
    ];
    // A save made on the map.
    let (mut first, folder) = with_saves(in_mode(Scene::Map), "circles");
    save(&mut first, 7);

    for (circle, with) in circles {
        let next = log::since(u64::MAX, |_| {});
        let app = noted(App::new(Config::default()), GameState::InGame);
        let (app, other) = with_saves(app, "circle");
        app.world().resource_mut::<Saves>().set_folder(&folder);
        let mut app = with(app).insert_resource(Rounds {
            ran: 0,
            warned: 0,
            next,
        });
        // As the frame starts, after its tick, and as it ends.
        app.update(TICK, &[]);
        round(app.world());
        let rounds = app.world().resource::<Rounds>();
        assert_eq!((rounds.ran, rounds.warned), (3 * 32 + 1, 3), "{circle}");
        drop(rounds);
        assert_eq!(app.world().resource::<TickStats>().ticks, 1, "{circle}");
        let _ = fs::remove_dir_all(&other);
    }
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_load_that_waits_at_the_limit_takes_the_place_of_a_save_asked_for_before_it() {
    let (mut first, folder) = with_saves(in_mode(Scene::Map), "before_a_circle");
    save(&mut first, 7);
    // Each play loads the save, which starts another.
    let app = noted(App::new(Config::default()), GameState::InGame).on_enter_mode(
        Scene::Map,
        "again",
        |world, _| load_slot(world),
    );
    let (mut app, other) = with_saves(app, "circle_after_a_save");
    app.world().resource_mut::<Saves>().set_folder(&folder);
    app.world().resource_mut::<Saves>().save("slot2");
    app.update(TICK, &[]);
    assert!(!app.world().resource::<Saves>().exists("slot2"));
    let _ = (fs::remove_dir_all(&folder), fs::remove_dir_all(&other));
}

// -- the mode that a play starts in --------------------------------------------

#[test]
fn each_play_starts_in_the_first_mode() {
    for next in [GameState::MainMenu, loading("meadow"), loading("pond")] {
        let mut app = noted(level_app(true), loading("meadow"));
        play(&mut app);
        assert!(modes(&app).is(Scene::Map));
        ask(app.world(), Scene::Battle);
        app.update(TICK, &[]);
        assert!(modes(&app).is(Scene::Battle));

        go(app.world(), next.clone());
        app.update(TICK, &[]);
        assert!(!modes(&app).in_play(), "{next}");
        if next == GameState::MainMenu {
            go(app.world(), GameState::InGame);
        }
        play(&mut app);
        assert_eq!(modes(&app).mode(), Scene::Map, "{next}");
    }
}

/// What a game in a battle asks for in its next tick: the state `next` and
/// the dock, in the order that `dock_first` says. A resource.
struct Asks {
    next: Option<GameState>,
    dock_first: bool,
}

/// Has a game that is in a battle ask for the dock and for the state `next`
/// in one tick, in both orders, and checks that the play after starts in
/// `expected`.
#[track_caller]
fn assert_next_mode(next: &GameState, expected: Scene) {
    for dock_first in [true, false] {
        let app = noted(level_app(true), loading("meadow")).insert_resource(Asks {
            next: None,
            dock_first,
        });
        let mut app =
            app.add_fixed_system_in_mode(Scene::Battle, FixedStage::Gameplay, "ask", |world, _| {
                let asks = &mut *world.resource_mut::<Asks>();
                let Some(next) = asks.next.take() else {
                    return;
                };
                if asks.dock_first {
                    ask(world, Scene::Dock);
                    go(world, next);
                } else {
                    go(world, next);
                    ask(world, Scene::Dock);
                }
            });
        play(&mut app);
        ask(app.world(), Scene::Battle);
        app.update(TICK, &[]);
        log_of(&app);

        app.world().resource_mut::<Asks>().next = Some(next.clone());
        app.update(TICK, &[]);
        // The battle is the last mode of its play: the dock is never entered
        // in it. Once it is left, the mode is the next play's.
        assert_eq!(
            log_of(&app)[..3],
            [
                "exit mode to None: InGame, Battle".to_string(),
                format!("exit state: InGame, {expected:?}"),
                format!("enter state: {next}, {expected:?}"),
            ],
            "the dock first: {dock_first}"
        );
        if !matches!(next, GameState::Loading(_)) {
            go(app.world(), GameState::InGame);
        }
        play(&mut app);
        assert_eq!(
            log_of(&app).last(),
            Some(&format!("enter mode from None: InGame, {expected:?}")),
            "the dock first: {dock_first}"
        );
    }
}

#[test]
fn a_mode_asked_for_along_with_a_level_is_the_one_its_play_starts_in() {
    assert_next_mode(&loading("pond"), Scene::Dock);
    // One that a game asked for as its player quit has no say in the next
    // game.
    assert_next_mode(&GameState::MainMenu, Scene::Map);
    assert_next_mode(&GameState::Boot, Scene::Map);
}

#[test]
fn a_mode_asked_for_along_with_a_level_is_dropped_as_its_loading_is_left_for_the_menu() {
    let engage = |app: &mut App| {
        ask(app.world(), Scene::Battle);
        go(app.world(), loading("pond"));
        app.update(TICK, &[]);
        assert!(
            app.world()
                .resource::<StateMachine>()
                .is(StateKind::Loading)
        );
        assert!(modes(app).is(Scene::Battle));
    };
    let mut app = noted(level_app(true), loading("meadow"));
    play(&mut app);
    for menu in [GameState::MainMenu, GameState::Boot] {
        engage(&mut app);
        go(app.world(), menu.clone());
        app.update(TICK, &[]);
        assert!(modes(&app).is(Scene::Map), "{menu}");
        // A new game.
        go(app.world(), loading("meadow"));
        play(&mut app);
        assert_eq!(place(&app), at("meadow", Scene::Map), "{menu}");
    }
}

#[test]
fn a_mode_asked_for_along_with_a_level_is_that_levels_alone() {
    // The loading of a battle on the pond is left for the meadow, with a mode
    // asked for along with that, or none.
    for (along, first) in [
        (None, Scene::Map),
        (Some(Scene::Dock), Scene::Dock),
        (Some(Scene::Battle), Scene::Battle),
    ] {
        let mut app = noted(level_app(true), GameState::MainMenu);
        app.update(TICK, &[]);
        ask(app.world(), Scene::Battle);
        go(app.world(), loading("pond"));
        app.update(TICK, &[]);
        // The loading screen may say where the game goes.
        assert!(modes(&app).is(Scene::Battle) && !modes(&app).in_play());
        if let Some(mode) = along {
            ask(app.world(), mode);
        }
        go(app.world(), loading("meadow"));
        play(&mut app);
        assert_eq!(place(&app), at("meadow", first), "{along:?}");
    }
}

#[test]
fn a_mode_chosen_before_the_main_menu_is_the_first_plays() {
    // Before the first frame, which enters the menu or `Boot`, and in `Boot`.
    for start in [GameState::MainMenu, GameState::Boot] {
        let mut app = noted(App::new(Config::default()), start.clone());
        ask(app.world(), Scene::Dock);
        for next in [GameState::MainMenu, GameState::InGame] {
            app.update(TICK, &[]);
            assert!(modes(&app).is(Scene::Dock) && !modes(&app).in_play());
            go(app.world(), next);
        }
        play(&mut app);
        assert!(modes(&app).is(Scene::Dock), "from {start}");
    }
}

#[test]
fn a_level_and_its_mode_asked_for_as_a_mode_is_entered_stay_together() {
    // The level's loading comes next, and the mode waits for the level.
    let mut app = noted(level_app(true), loading("meadow")).on_enter_mode(
        Scene::Map,
        "come_home",
        |world, change| {
            if change.from == Some(Scene::Battle) {
                go(world, loading("pond"));
                ask(world, Scene::Dock);
            }
        },
    );
    for ticks in [1, 3] {
        go(app.world(), loading("meadow"));
        play(&mut app);
        ask(app.world(), Scene::Battle);
        app.update(TICK, &[]);
        ask(app.world(), Scene::Map);
        log_of(&app);
        app.update(TICK * ticks, &[]);
        play(&mut app);
        assert_eq!(
            log_of_modes(&app),
            [
                "exit mode to Some(Map): InGame, Battle",
                "enter mode from Some(Battle): InGame, Map",
                "exit mode to None: InGame, Map",
                "enter mode from None: InGame, Dock",
            ],
            "{ticks} ticks a frame"
        );
        assert_eq!(place(&app), at("pond", Scene::Dock));
    }
}

#[test]
fn a_mode_chosen_for_a_play_that_goes_on_to_its_level_at_once_is_the_levels() {
    // The menu chooses the mode, and `InGame` loads the level.
    let mut app = noted(level_app(true), GameState::MainMenu).on_enter(
        StateKind::InGame,
        "load",
        |world, transition| {
            if transition.from == Some(GameState::MainMenu) {
                go(world, loading("pond"));
            }
        },
    );
    app.update(TICK, &[]);
    for chosen in [Some(Scene::Battle), None] {
        if let Some(mode) = chosen {
            ask(app.world(), mode);
        }
        go(app.world(), GameState::InGame);
        app.update(TICK, &[]);
        play(&mut app);
        let expected = chosen.unwrap_or(Scene::Map);
        assert_eq!(place(&app), at("pond", expected));
        go(app.world(), GameState::MainMenu);
        app.update(TICK, &[]);
    }
}

#[test]
fn a_mode_chosen_out_of_play_is_the_next_plays_alone() {
    // In the main menu, and behind the loading screen.
    let mut app = noted(level_app(true), GameState::MainMenu).add_frame_system_in(
        StateKind::Loading,
        FrameStage::Ui,
        "choose",
        |world, _| ask(world, Scene::Battle),
    );
    app.update(TICK, &[]);
    ask(app.world(), Scene::Dock);
    assert!(modes(&app).is(Scene::Dock));
    go(app.world(), GameState::InGame);
    play(&mut app);
    assert!(modes(&app).is(Scene::Dock));

    go(app.world(), loading("pond"));
    play(&mut app);
    assert!(modes(&app).is(Scene::Battle));

    go(app.world(), GameState::MainMenu);
    app.update(TICK, &[]);
    go(app.world(), GameState::InGame);
    play(&mut app);
    assert!(modes(&app).is(Scene::Map));
}

// -- saves ---------------------------------------------------------------------

nadir_scene::reflect_newtype! {
    /// A game's component and resource that saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Gold(i32);
}

/// A ship, which saves keep by its id.
struct Ship;
impl Component for Ship {}

/// A folder of its own for the slots of the test `test`, removed if a run
/// before left it.
fn folder(test: &str) -> PathBuf {
    let folder = env::temp_dir().join(format!("nadir-modes-{test}-{}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
}

/// `app` with its gold and its slots, in a folder of the test `test`, which
/// also notes its gold in the modes' systems.
fn with_saves(app: App, test: &str) -> (App, PathBuf) {
    let folder = folder(test);
    let mut app = app
        .register_saved_resource::<Gold>()
        .insert_resource(Gold(0));
    for &mode in Scene::ALL {
        app = app
            .on_enter_mode(mode, "enter_rich", |world, _| {
                note(world, &format!("with {}", world.resource::<Gold>().0));
            })
            .on_exit_mode(mode, "exit_rich", |world, _| {
                note(world, &format!("with {}", world.resource::<Gold>().0));
            })
            .add_fixed_system_in_mode(mode, FixedStage::Gameplay, "tick", |world, _| {
                note(world, "tick");
            });
    }
    app.world().resource_mut::<Saves>().set_folder(&folder);
    (app, folder)
}

/// Sets the gold, and asks for a save of the slot, then runs a frame.
fn save(app: &mut App, gold: i32) {
    app.world().resource_mut::<Gold>().0 = gold;
    app.world().resource_mut::<Saves>().save("slot1");
    app.update(TICK, &[]);
    app.world().resource_mut::<Gold>().0 = -1;
}

fn load(app: &App) {
    load_slot(app.world());
}

/// Asks for the slot to be loaded, as a system does.
fn load_slot(world: &World) {
    world.resource_mut::<Saves>().load("slot1");
}

/// What the save in the slot `slot` of `folder` keeps: the gold, the mode,
/// and the change that was queued, empty if none was.
#[track_caller]
fn kept(folder: &Path, slot: &str) -> (i64, String, String) {
    let path = folder.join(format!("{slot}.ksav"));
    let save = nadir_scene::read_file(&path, nadir_codec::Limits::default()).expect("a save");
    let of = |name: &str| {
        let mut globals = save.data.globals.iter();
        let (_, value) = globals.find(|(global, _)| global == name).expect(name);
        value
    };
    let mode = |key: &str| {
        let name = of("Scene").get(key).and_then(|mode| mode.as_str());
        name.unwrap_or_default().to_string()
    };
    let gold = of("Gold").as_i64().expect("a number");
    (gold, mode("mode"), mode("queued"))
}

#[test]
fn a_save_made_in_a_mode_loads_into_it_through_its_level() {
    let (mut app, folder) = with_saves(noted(level_app(true), loading("meadow")), "level");
    play(&mut app);
    ask(app.world(), Scene::Battle);
    app.update(TICK, &[]);
    save(&mut app, 7);
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    log_of(&app);

    load(&app);
    play(&mut app);
    assert_eq!(
        log_of(&app),
        [
            "tick: InGame, Dock",
            // The play that the save replaces ends, in the world it was in.
            "exit mode to None: InGame, Dock",
            "with -1: InGame, Dock",
            "exit state: InGame, Map",
            "enter state: Loading(meadow), Map",
            "exit state: Loading(meadow), Map",
            "enter state: InGame, Map",
            // Then the save is restored, and brings its mode.
            "enter mode of a save from None: InGame, Battle",
            "with 7: InGame, Battle",
            "tick: InGame, Battle",
        ]
    );
    assert_eq!(
        app.world().resource::<CurrentLevel>().name(),
        Some("meadow")
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_of_no_level_loads_into_its_mode_between_two_ticks() {
    let (mut app, folder) = with_saves(in_mode(Scene::Battle), "in_place");
    save(&mut app, 7);
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    log_of(&app);

    load(&app);
    // One more change is asked for meanwhile: the save's play has no part in
    // it.
    ask(app.world(), Scene::Map);
    app.update(TICK * 2, &[]);
    assert_eq!(
        log_of(&app),
        [
            "exit mode to Some(Map): InGame, Dock",
            "with -1: InGame, Dock",
            "enter mode from Some(Dock): InGame, Map",
            "with -1: InGame, Map",
            "tick: InGame, Map",
            "exit mode to None: InGame, Map",
            "with -1: InGame, Map",
            "enter mode of a save from None: InGame, Battle",
            "with 7: InGame, Battle",
            "tick: InGame, Battle",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_change_queued_as_a_save_was_made_comes_before_a_tick_of_its_play() {
    struct Once(bool);
    // The tick that asks for the battle saves the game too.
    let app = in_mode(Scene::Map)
        .insert_resource(Once(true))
        .add_fixed_system_in_mode(Scene::Map, FixedStage::Input, "meet", |world, _| {
            if std::mem::take(&mut world.resource_mut::<Once>().0) {
                ask(world, Scene::Battle);
                world.resource_mut::<Saves>().save("slot1");
            }
        });
    let (mut app, folder) = with_saves(app, "queued");
    let after = [
        "exit mode to Some(Battle): InGame, Map",
        "enter mode from Some(Map): InGame, Battle",
        "tick: InGame, Battle",
    ];
    let without_gold = |app: &App| -> Vec<String> {
        let mut noted = log_of(app);
        noted.retain(|line| !line.starts_with("with"));
        noted
    };
    app.update(TICK * 2, &[]);
    let noted = without_gold(&app);
    assert_eq!(noted[0], "tick: InGame, Map");
    assert_eq!(noted[1..], after);

    // The game that is loaded goes on as the one that was saved did.
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    log_of(&app);
    load(&app);
    app.update(TICK * 2, &[]);
    let noted = without_gold(&app);
    assert_eq!(
        noted[..3],
        [
            "tick: InGame, Dock",
            "exit mode to None: InGame, Dock",
            "enter mode of a save from None: InGame, Map",
        ]
    );
    assert_eq!(noted[3..], after);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_the_systems_of_a_mode_ask_for_is_made_before_the_next_tick() {
    for frames in PACINGS {
        let app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_mode(Scene::Map)
            .on_enter_mode(Scene::Battle, "autosave", |world, _| {
                world.resource_mut::<Saves>().save("as_it_began");
            })
            .on_exit_mode(Scene::Battle, "autosave", |world, _| {
                world.resource_mut::<Saves>().save("as_it_ended");
            })
            // Each tick earns a coin.
            .add_fixed_system(FixedStage::Gameplay, "earn", |world, tick| {
                world.resource_mut::<Gold>().0 += 1;
                match tick.index {
                    1 => ask(world, Scene::Battle),
                    3 => ask(world, Scene::Dock),
                    _ => {}
                }
            });
        let (mut app, folder) = with_saves(app, "asked_by_a_mode");
        run(&mut app, frames);
        let none = String::new;
        assert_eq!(
            kept(&folder, "as_it_began"),
            (2, "Battle".into(), none()),
            "{frames:?}"
        );
        // Once the whole change is made.
        assert_eq!(
            kept(&folder, "as_it_ended"),
            (4, "Dock".into(), none()),
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_load_that_the_systems_of_a_mode_ask_for_is_made_before_the_next_tick() {
    for frames in PACINGS {
        let app = App::new(Config::default())
            .insert_resource(Log::default())
            .insert_resource(StateMachine::new(GameState::InGame))
            .add_mode(Scene::Map)
            // A battle lost goes back to the last save.
            .on_enter_mode(Scene::Dock, "try_again", |world, _| load_slot(world))
            .add_fixed_system(FixedStage::Gameplay, "earn", |world, tick| {
                let gold = world.resource::<Gold>().0;
                note(world, &format!("tick {} with {gold}", tick.index));
                world.resource_mut::<Gold>().0 += 1;
                match tick.index {
                    0 => ask(world, Scene::Battle),
                    1 => world.resource_mut::<Saves>().save("slot1"),
                    3 => ask(world, Scene::Dock),
                    _ => {}
                }
            });
        let (mut app, folder) = with_saves(app, "lost");
        run(&mut app, frames);
        let mut noted = log_of(&app);
        noted.retain(|line| line.starts_with("tick "));
        assert_eq!(
            noted,
            [
                "tick 0 with 0: InGame, Map",
                "tick 1 with 1: InGame, Battle",
                "tick 2 with 2: InGame, Battle",
                "tick 3 with 3: InGame, Battle",
                "tick 4 with 2: InGame, Battle",
                "tick 5 with 3: InGame, Battle",
            ],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_save_asked_for_as_a_play_begins_has_what_its_mode_brought() {
    // The state's enter system asks, and then the mode's launches the fleet,
    // which a save that is loaded has already.
    let app = noted(App::new(Config::default()), GameState::MainMenu)
        .on_enter(StateKind::InGame, "autosave", |world, _| {
            world.resource_mut::<Saves>().save("slot1");
        })
        .on_enter_mode(Scene::Map, "launch", |world, change| {
            if !change.restored {
                world.resource_mut::<Gold>().0 += 12;
            }
        });
    let (mut app, folder) = with_saves(app, "as_a_play_begins");
    app.update(TICK, &[]);
    go(app.world(), GameState::InGame);
    app.update(Duration::ZERO, &[]);
    assert_eq!(kept(&folder, "slot1"), (12, "Map".into(), String::new()));

    load(&app);
    app.update(TICK, &[]);
    assert_eq!(*app.world().resource::<Gold>(), Gold(12));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_made_as_the_game_asks_for_a_level_and_its_mode_keeps_neither() {
    let app = that_asks(noted(level_app(true), loading("meadow")));
    let (mut app, folder) = with_saves(app, "engaged");
    play(&mut app);
    // A battle on a level of its own, after a save.
    next_tick(&mut app, |world| {
        world.resource_mut::<Saves>().save("slot1");
        ask(world, Scene::Battle);
        go(world, loading("pond"));
    });
    play(&mut app);
    assert_eq!(place(&app), at("pond", Scene::Battle));
    log_of(&app);

    // The save is of the map that the battle was met on.
    load(&app);
    play(&mut app);
    assert_eq!(place(&app), at("meadow", Scene::Map));
    assert_eq!(modes(&app).queued(), None);
    assert_eq!(
        log_of_modes(&app),
        [
            "exit mode to None: InGame, Battle",
            "enter mode of a save from None: InGame, Map",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_made_as_the_player_quits_keeps_the_change_asked_for() {
    let (mut app, folder) = with_saves(that_asks(in_mode(Scene::Map)), "quitting");
    next_tick(&mut app, |world| {
        ask(world, Scene::Battle);
        world.resource_mut::<Saves>().save("slot1");
        go(world, GameState::MainMenu);
    });
    assert!(modes(&app).is(Scene::Map) && !modes(&app).in_play());
    log_of(&app);

    load(&app);
    app.update(TICK, &[]);
    go(app.world(), GameState::InGame);
    app.update(TICK, &[]);
    assert_eq!(
        log_of_modes(&app),
        [
            "enter mode of a save from None: InGame, Map",
            "exit mode to Some(Battle): InGame, Map",
            "enter mode from Some(Map): InGame, Battle",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

/// Loads the slot in the tick that also asks for a mode, which goes with the
/// play that the load ends.
fn dock_and_load(world: &World) {
    ask(world, Scene::Dock);
    world.resource_mut::<Saves>().load("slot1");
}

/// Makes the save in the slot of `folder` one that does not fit: of a game
/// whose gold was not a number.
fn spoil(folder: &Path) {
    let path = folder.join("slot1.ksav");
    let limits = nadir_codec::Limits::default();
    let mut data = nadir_scene::read_file(&path, limits).expect("a save").data;
    for (name, value) in &mut data.globals {
        if name == "Gold" {
            *value = nadir_scene::Value::String("much".to_string());
        }
    }
    nadir_scene::write_file(&path, &data, "1").expect("a save");
}

#[test]
fn a_save_that_does_not_fit_leaves_the_play_it_was_to_replace_as_it_is() {
    let (mut app, folder) = with_saves(in_mode(Scene::Battle), "misfit");
    save(&mut app, 7);
    spoil(&folder);
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    log_of(&app);

    load(&app);
    let before = modes(&app);
    app.update(TICK * 2, &[]);
    assert_eq!(modes(&app), before);
    assert_eq!(*app.world().resource::<Gold>(), Gold(-1));
    assert_eq!(log_of(&app), ["tick: InGame, Dock", "tick: InGame, Dock"]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_does_not_fit_leaves_the_mode_chosen_in_the_main_menu() {
    let (mut app, folder) = with_saves(in_mode(Scene::Battle), "misfit_menu");
    save(&mut app, 7);
    spoil(&folder);
    go(app.world(), GameState::MainMenu);
    app.update(TICK, &[]);
    ask(app.world(), Scene::Dock);
    let before = modes(&app);
    load(&app);
    app.update(TICK, &[]);
    assert!(before.is(Scene::Dock));
    assert_eq!(modes(&app), before);
    assert_eq!(*app.world().resource::<Gold>(), Gold(-1));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_load_that_an_exit_system_breaks_fails_and_a_new_play_starts() {
    // The save fits until the play that it replaces has ended.
    let app = in_mode(Scene::Battle).on_exit_mode(Scene::Battle, "forget_the_types", |world, _| {
        *world.resource_mut::<TypeRegistry>() = TypeRegistry::new();
    });
    let (mut app, folder) = with_saves(that_asks(app), "broken");
    save(&mut app, 7);
    log_of(&app);
    next_tick(&mut app, dock_and_load);
    assert_eq!(*app.world().resource::<Gold>(), Gold(-1));
    assert_eq!(
        log_of_modes(&app),
        [
            "exit mode to None: InGame, Battle",
            "enter mode from None: InGame, Map",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_does_not_fit_its_level_leaves_a_new_games_play_there() {
    let app = that_asks(noted(level_app(true), loading("meadow")));
    let (mut app, folder) = with_saves(app, "misfit_level");
    play(&mut app);
    ask(app.world(), Scene::Battle);
    app.update(TICK, &[]);
    save(&mut app, 7);
    let path = folder.join("slot1.ksav");
    let limits = nadir_codec::Limits::default();
    let mut data = nadir_scene::read_file(&path, limits).expect("a save").data;
    data.globals
        .push(("Weather".to_string(), nadir_scene::Value::Null));
    nadir_scene::write_file(&path, &data, "1").expect("a save");
    log_of(&app);

    next_tick(&mut app, dock_and_load);
    play(&mut app);
    let noted = log_of(&app);
    assert_eq!(
        noted[noted.len() - 3..],
        [
            "enter mode from None: InGame, Map",
            "with -1: InGame, Map",
            "tick: InGame, Map",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_from_before_the_game_had_modes_loads_into_the_first() {
    struct Once(bool);
    // In place, and through its level.
    for start in [GameState::InGame, loading("meadow")] {
        let folder = folder("older");
        // The game as it was: the same gold, and no modes.
        let mut old = level_app(true)
            .register_saved_resource::<Gold>()
            .insert_resource(Gold(5))
            .insert_resource(StateMachine::new(start.clone()));
        old.world().resource_mut::<Saves>().set_folder(&folder);
        play(&mut old);
        old.world().resource_mut::<Saves>().save("slot1");
        old.update(TICK, &[]);
        assert!(folder.join("slot1.ksav").is_file());

        let mut app = noted(level_app(true), start.clone());
        play(&mut app);
        ask(app.world(), Scene::Battle);
        app.update(TICK, &[]);
        // The tick that loads the save asks for a mode too, which has no say
        // in the play that goes on from the save, though it brings none.
        let app = app.insert_resource(Once(true)).add_fixed_system_in_mode(
            Scene::Battle,
            FixedStage::Input,
            "give_up",
            |world, _| {
                if std::mem::take(&mut world.resource_mut::<Once>().0) {
                    world.resource_mut::<Saves>().load("slot1");
                    ask(world, Scene::Dock);
                }
            },
        );
        let (mut app, other) = with_saves(app, "newer");
        app.world().resource_mut::<Saves>().set_folder(&folder);
        log_of(&app);
        app.update(TICK, &[]);
        play(&mut app);
        let mut noted = log_of(&app);
        noted.retain(|line| !line.contains("state"));
        assert_eq!(
            noted,
            [
                "tick: InGame, Battle",
                "exit mode to None: InGame, Battle",
                "with 0: InGame, Battle",
                "enter mode of a save from None: InGame, Map",
                "with 5: InGame, Map",
                "tick: InGame, Map",
            ],
            "from {start}"
        );
        let _ = (fs::remove_dir_all(&folder), fs::remove_dir_all(&other));
    }
}

#[test]
fn a_save_loaded_in_the_main_menu_brings_the_mode_of_the_play_after() {
    let (mut app, folder) = with_saves(in_mode(Scene::Battle), "from_menu");
    save(&mut app, 7);
    go(app.world(), GameState::MainMenu);
    app.update(TICK, &[]);
    log_of(&app);

    load(&app);
    app.update(TICK, &[]);
    assert!(log_of(&app).is_empty(), "no play is on");
    assert!(!modes(&app).in_play() && modes(&app).is(Scene::Battle));
    go(app.world(), GameState::InGame);
    app.update(TICK, &[]);
    assert_eq!(
        log_of(&app),
        [
            "exit state: MainMenu, Battle",
            "enter state: InGame, Battle",
            "enter mode of a save from None: InGame, Battle",
            "with 7: InGame, Battle",
            "tick: InGame, Battle",
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_restored_before_the_main_menu_shows_is_the_play_that_goes_on_from_there() {
    let app = that_asks(in_mode(Scene::Battle));
    let (mut app, folder) = with_saves(app, "behind_menu");
    save(&mut app, 7);
    let goes_on = |app: &mut App, from: &str| {
        log_of(app);
        go(app.world(), GameState::MainMenu);
        app.update(TICK, &[]);
        go(app.world(), GameState::InGame);
        app.update(TICK, &[]);
        assert_eq!(
            log_of_modes(app),
            ["enter mode of a save from None: InGame, Battle"],
            "{from}"
        );
    };
    // In `Boot`, as the program starts.
    go(app.world(), GameState::Boot);
    app.update(TICK, &[]);
    load(&app);
    app.update(TICK, &[]);
    goes_on(&mut app, "in Boot");

    // In the tick that leaves the play for the menu.
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    next_tick(&mut app, |world| {
        world.resource_mut::<Saves>().load("slot1");
        go(world, GameState::MainMenu);
    });
    assert!(
        app.world()
            .resource::<StateMachine>()
            .is(StateKind::MainMenu)
    );
    goes_on(&mut app, "as the play ends");
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_level_started_after_a_save_was_loaded_in_the_main_menu_is_a_new_game() {
    let app = noted(level_app(true), GameState::InGame);
    let (mut app, folder) = with_saves(app, "new_game");
    ask(app.world(), Scene::Battle);
    app.update(TICK, &[]);
    // The save keeps a change too.
    ask(app.world(), Scene::Dock);
    app.world().resource_mut::<Saves>().save("slot1");
    for chosen in [None, Some(Scene::Battle)] {
        go(app.world(), GameState::MainMenu);
        app.update(TICK, &[]);
        load(&app);
        app.update(TICK, &[]);
        log_of(&app);
        // With a mode of its own, or none.
        if let Some(mode) = chosen {
            ask(app.world(), mode);
        }
        go(app.world(), loading("meadow"));
        app.update(TICK, &[]);
        play(&mut app);
        let first = chosen.unwrap_or(Scene::Map);
        assert_eq!(
            log_of_modes(&app),
            [format!("enter mode from None: InGame, {first:?}")]
        );
    }
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_level_asked_for_while_a_saves_level_loads_has_the_mode_asked_for_with_it() {
    let app = noted(level_app(true), loading("meadow"));
    let (mut app, folder) = with_saves(app, "other_level");
    play(&mut app);
    ask(app.world(), Scene::Dock);
    app.update(TICK, &[]);
    save(&mut app, 7);
    load(&app);
    app.update(TICK, &[]);
    assert_eq!(app.world().resource::<Saves>().loading(), Some("slot1"));
    log_of(&app);

    ask(app.world(), Scene::Battle);
    go(app.world(), loading("pond"));
    app.update(TICK, &[]);
    assert_eq!(app.world().resource::<Saves>().loading(), None);
    play(&mut app);
    assert_eq!(place(&app), at("pond", Scene::Battle));
    assert_eq!(log_of_modes(&app), ["enter mode from None: InGame, Battle"]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn an_older_save_loaded_after_another_starts_in_the_first_mode() {
    let (mut app, folder) = with_saves(in_mode(Scene::Battle), "older_after");
    save(&mut app, 7);
    // The same save, from before the game had modes.
    let limits = nadir_codec::Limits::default();
    let newer = nadir_scene::read_file(&folder.join("slot1.ksav"), limits);
    let mut data = newer.expect("a save").data;
    data.globals.retain(|(name, _)| name != "Scene");
    nadir_scene::write_file(&folder.join("slot2.ksav"), &data, "1").expect("a save");

    go(app.world(), GameState::MainMenu);
    app.update(TICK, &[]);
    for slot in ["slot1", "slot2"] {
        app.world().resource_mut::<Saves>().load(slot);
        app.update(TICK, &[]);
    }
    log_of(&app);
    go(app.world(), GameState::InGame);
    app.update(TICK, &[]);
    assert_eq!(
        log_of_modes(&app),
        ["enter mode of a save from None: InGame, Map"]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_is_whole_though_an_exit_system_despawns_what_it_does_not_know() {
    /// How many entities without an id the sweep spares: a resource.
    struct Spares(usize);
    /// Despawns every other entity without an id.
    fn sweep(world: &World, _: &ModeChange<Scene>) {
        let mut all = Vec::new();
        world.entities_into(&mut all);
        let kept = world.read::<SaveId>();
        let unknown = all.into_iter().filter(|&entity| !kept.contains(entity));
        for entity in unknown.skip(world.resource::<Spares>().0) {
            world.commands().despawn(entity);
        }
    }
    for spares in [0, 1, 2] {
        let app = in_mode(Scene::Battle)
            .insert_resource(Spares(spares))
            .on_exit_mode(Scene::Battle, "sweep", sweep);
        let (mut app, folder) = with_saves(app, "swept");
        // A ship and its turret, which a save keeps.
        let ids = [(); 2].map(|()| app.world().resource_mut::<SaveIds>().assign());
        let ship = app.world_mut().spawn().with(ids[0]).id();
        app.world_mut().spawn().with(ids[1]).with(Parent {
            entity: ship,
            offset: nadir_core::Vec2::ZERO,
            rotation: 0.0,
        });
        save(&mut app, 7);

        load(&app);
        app.update(TICK, &[]);
        let world = app.world();
        assert_eq!(*world.resource::<Gold>(), Gold(7));
        assert_eq!(world.entity_count(), 2, "spares {spares}");
        let saved = world.read::<SaveId>();
        let of = |id: SaveId| saved.iter().find(|&(_, &it)| it == id).map(|(it, _)| it);
        let [ship, turret] = ids.map(|id| of(id).expect("an entity of the save"));
        let parents = world.read::<Parent>();
        assert_eq!(parents.get(turret).map(|it| it.entity), Some(ship));
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn the_exit_systems_of_the_play_a_save_replaces_see_its_world_and_change_none_of_the_save() {
    fn ships(world: &World) -> usize {
        world.read::<Ship>().len()
    }
    /// Despawns every ship, and launches one that is not the save's.
    fn sweep(world: &World, _: &ModeChange<Scene>) {
        let all = world.entity_count();
        note(world, &format!("{} ships of {all} entities", ships(world)));
        let mut commands = world.commands();
        for &ship in world.read::<Ship>().entities() {
            commands.despawn(ship);
        }
        commands.spawn().with(SaveId(900)).with(Ship);
        world.resource_mut::<Gold>().0 = 99;
    }
    let mut app = in_mode(Scene::Battle).on_exit_mode(Scene::Battle, "sweep", sweep);
    app.world_mut().register::<Ship>();
    let (mut app, folder) = with_saves(app, "sweep");
    let id = app.world().resource_mut::<SaveIds>().assign();
    app.world_mut().spawn().with(id).with(Ship);
    save(&mut app, 7);
    app.world_mut().spawn().with(Ship);
    log_of(&app);

    load(&app);
    app.update(TICK, &[]);
    let seen = "2 ships of 2 entities: InGame, Battle".to_string();
    assert!(log_of(&app).contains(&seen));
    // The save's one entity, without the component that saves do not keep.
    let world = app.world();
    let ids: Vec<SaveId> = world.read::<SaveId>().iter().map(|(_, &id)| id).collect();
    assert_eq!(ids, [id]);
    assert_eq!((ships(world), world.entity_count()), (0, 1));
    assert_eq!(*world.resource::<Gold>(), Gold(7));
    let _ = fs::remove_dir_all(&folder);
}

// -- groups --------------------------------------------------------------------

/// The group that the battles are in, beside the map's.
const ARENA: Group = Group(1);

/// Notes, as `battle: name`, whether the map stands still, whether the arena
/// is there, and how many entities the world has.
fn note_battle(world: &World, name: &str) {
    let groups = world.resource::<Groups>();
    let map = if groups.is_running(Group::MAIN) {
        "awake"
    } else {
        "asleep"
    };
    let arena = match world.resource::<CurrentLevel>().in_group(ARENA) {
        Some(level) => level.name().to_string(),
        None => "no arena".to_string(),
    };
    let entities = world.entity_count();
    let mut log = world.resource_mut::<Log>();
    log.0
        .push(format!("battle: {name}: {map}, {arena}, {entities}"));
}

/// What [`note_battle`] noted since the log was last asked for.
fn log_of_battles(app: &App) -> Vec<String> {
    let noted = log_of(app).into_iter();
    noted
        .filter_map(|line| line.strip_prefix("battle: ").map(str::to_string))
        .collect()
}

/// A game in play, on a map with no level, whose battles are each fought over
/// an arena in a group of its own while the map sleeps. Each tick notes the
/// battle as it finds it, and so do the systems that begin and end one.
fn with_battles() -> App {
    noted(level_app(true), GameState::InGame)
        .add_fixed_system(FixedStage::Input, "look", |world, tick| {
            note_battle(world, &format!("tick {}", tick.index));
        })
        .on_enter_mode(Scene::Battle, "begin", |world, change| {
            if change.restored {
                // A save made in a battle brings its groups back as they were.
                note_battle(world, "begin again");
                return;
            }
            note_battle(world, "begin");
            let mut groups = world.resource_mut::<Groups>();
            groups.sleep(Group::MAIN);
            groups.load_level_into("arena", ARENA);
        })
        .on_exit_mode(Scene::Battle, "end", |world, _| {
            note_battle(world, "end");
            let mut groups = world.resource_mut::<Groups>();
            groups.wake(Group::MAIN);
            groups.unload(ARENA);
        })
}

#[test]
fn a_save_asked_for_with_the_change_that_ends_a_battle_is_made_in_it() {
    for frames in PACINGS {
        let app =
            with_battles().add_fixed_system(
                FixedStage::Gameplay,
                "go_on",
                |world, tick| match tick.index {
                    0 => ask(world, Scene::Battle),
                    2 => {
                        ask(world, Scene::Map);
                        world.resource_mut::<Saves>().save("slot1");
                    }
                    4 => load_slot(world),
                    _ => {}
                },
            );
        let (mut app, folder) = with_saves(app, "battle_won");
        run(&mut app, frames);
        assert_eq!(
            kept(&folder, "slot1"),
            (0, "Battle".into(), "Map".into()),
            "{frames:?}"
        );
        assert_eq!(
            log_of_battles(&app),
            [
                "tick 0: awake, no arena, 0",
                "begin: awake, no arena, 0",
                // The arena has its tall tile, its stone and its buoy.
                "tick 1: asleep, arena, 3",
                "tick 2: asleep, arena, 3",
                "end: asleep, arena, 3",
                "tick 3: awake, no arena, 0",
                "tick 4: awake, no arena, 0",
                // The game that is loaded ends the battle as that one did.
                "begin again: asleep, arena, 3",
                "end: asleep, arena, 3",
                "tick 5: awake, no arena, 0",
            ],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_battle_that_a_load_ends_goes_with_what_no_save_keeps() {
    for frames in PACINGS {
        let app =
            with_battles().add_fixed_system(
                FixedStage::Gameplay,
                "go_on",
                |world, tick| match tick.index {
                    0 => world.resource_mut::<Saves>().save("slot1"),
                    1 => ask(world, Scene::Battle),
                    // Smoke, which has no id for a save to know it by.
                    2 => {
                        world.commands().spawn().with(ARENA);
                    }
                    3 => load_slot(world),
                    _ => {}
                },
            );
        let (mut app, folder) = with_saves(app, "smoke");
        run(&mut app, frames);
        assert_eq!(
            log_of_battles(&app)[3..],
            [
                "tick 2: asleep, arena, 3",
                "tick 3: asleep, arena, 4",
                "end: asleep, arena, 4",
                "tick 4: awake, no arena, 0",
                "tick 5: awake, no arena, 0",
            ],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_level_that_the_end_of_a_play_asks_for_is_not_in_the_game_that_is_loaded() {
    // No level is in the world, or in the save, but the one that the end of a
    // battle asks for.
    const HALL: Group = Group(2);
    fn halls(world: &World) -> Option<String> {
        let current = world.resource::<CurrentLevel>();
        current.in_group(HALL).map(|hall| hall.name().to_string())
    }
    for frames in PACINGS {
        let app = noted(level_app(true), GameState::InGame)
            .on_exit_mode(Scene::Battle, "debrief", |world, _| {
                world.resource_mut::<Groups>().load_level_into("pond", HALL);
            })
            .add_fixed_system(FixedStage::Gameplay, "go_on", |world, tick| {
                let hall = halls(world).unwrap_or_default();
                let mut log = world.resource_mut::<Log>();
                log.0.push(format!("battle: tick {}: {hall}", tick.index));
                drop(log);
                match tick.index {
                    0 => world.resource_mut::<Saves>().save("slot1"),
                    1 => ask(world, Scene::Battle),
                    2 => load_slot(world),
                    // Without a load, the hall is there.
                    3 => ask(world, Scene::Battle),
                    4 => ask(world, Scene::Map),
                    _ => {}
                }
            });
        let (mut app, folder) = with_saves(app, "debrief");
        run(&mut app, frames);
        assert_eq!(
            log_of_battles(&app),
            [
                "tick 0: ",
                "tick 1: ",
                "tick 2: ",
                "tick 3: ",
                "tick 4: ",
                "tick 5: pond",
            ],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_save_loaded_in_a_battle_ends_it_and_then_brings_its_own_groups() {
    for frames in PACINGS {
        let app =
            with_battles().add_fixed_system(
                FixedStage::Gameplay,
                "go_on",
                |world, tick| match tick.index {
                    0 => world.resource_mut::<Saves>().save("on_the_map"),
                    1 => ask(world, Scene::Battle),
                    2 => world.resource_mut::<Saves>().save("slot1"),
                    3 => load_slot(world),
                    4 => world.resource_mut::<Saves>().load("on_the_map"),
                    _ => {}
                },
            );
        let (mut app, folder) = with_saves(app, "in_battle");
        run(&mut app, frames);
        assert_eq!(
            log_of_battles(&app),
            [
                "tick 0: awake, no arena, 0",
                "tick 1: awake, no arena, 0",
                "begin: awake, no arena, 0",
                "tick 2: asleep, arena, 3",
                "tick 3: asleep, arena, 3",
                // What the battle's end asks for is done to that battle, not
                // to the one of the save.
                "end: asleep, arena, 3",
                "begin again: asleep, arena, 3",
                "tick 4: asleep, arena, 3",
                "end: asleep, arena, 3",
                "tick 5: awake, no arena, 0",
            ],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

// -- what the app is told ------------------------------------------------------

/// What `f` panics with.
fn panic_of(f: impl FnOnce() -> App) -> String {
    let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(f()))) else {
        panic!("no panic");
    };
    match payload.downcast::<String>() {
        Ok(message) => *message,
        Err(payload) => payload
            .downcast::<&str>()
            .map(|message| message.to_string())
            .expect("a message"),
    }
}

nadir_scene::reflect_enum! {
    /// The modes of another game.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Tour { Museum }
}

impl Mode for Tour {}

#[test]
fn a_game_has_one_enum_of_modes_and_names_it_before_its_systems() {
    let app = || App::new(Config::default());
    let twice = "`App::add_mode` was called twice: a game has one enum of modes";
    assert_eq!(
        panic_of(|| app().add_mode(Scene::Map).add_mode(Scene::Battle)),
        twice
    );
    assert_eq!(
        panic_of(|| app().add_mode(Scene::Map).add_mode(Tour::Museum)),
        twice
    );
    let other = "`Scene` is not the enum of the game's modes: give it to `App::add_mode` first";
    let adds: [fn(App) -> App; 6] = [
        |app| app.on_enter_mode(Scene::Map, "enter", |_, _| {}),
        |app| app.on_exit_mode(Scene::Map, "exit", |_, _| {}),
        |app| app.add_fixed_system_in_mode(Scene::Map, FixedStage::Input, "tick", |_, _| {}),
        |app| app.add_frame_system_in_mode(Scene::Map, FrameStage::Ui, "frame", |_, _| {}),
        |app| {
            let (stage, access) = (FixedStage::Input, Access::new());
            app.add_fixed_system_in_mode_with(Scene::Map, stage, "tick", |_, _| {}, access)
        },
        |app| {
            let (stage, access) = (FrameStage::Ui, Access::new());
            app.add_frame_system_in_mode_with(Scene::Map, stage, "frame", |_, _| {}, access)
        },
    ];
    for add in adds {
        assert_eq!(panic_of(|| add(app())), other);
        assert_eq!(panic_of(|| add(app().add_mode(Tour::Museum))), other);
        let _added: App = add(app().add_mode(Scene::Dock));
    }
}

/// A frame of many ticks in a mode, whose systems' conditions are asked for
/// each, allocates nothing.
#[cfg(feature = "dev")]
#[test]
fn a_frame_of_ticks_in_a_mode_allocates_nothing() {
    /// The ticks of the mode, and its frames.
    struct Ran(u32, u32);
    let mut app = App::new(Config::default())
        .insert_resource(StateMachine::new(GameState::InGame))
        .insert_resource(Ran(0, 0))
        .add_mode(Scene::Map)
        .add_fixed_system_in_mode(Scene::Map, FixedStage::Gameplay, "fly", |world, _| {
            world.resource_mut::<Ran>().0 += 1;
        })
        .add_frame_system_in_mode(Scene::Map, FrameStage::Ui, "hud", |world, _| {
            world.resource_mut::<Ran>().1 += 1;
        });
    for _ in 0..5 {
        app.update(TICK, &[]);
    }
    *app.world().resource_mut::<Ran>() = Ran(0, 0);
    let start = nadir_platform::thread_alloc_counts();
    app.update(Duration::from_secs(1), &[]);
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    let &Ran(ticks, frames) = &*app.world().resource::<Ran>();
    assert_eq!((ticks, frames), (15, 1));
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
}

#[test]
fn the_main_loop_lists_the_modes_systems_in_the_order_they_run() {
    let mut app = App::new(Config::default());
    assert!(app.states().modes().describe().is_empty());
    app = app
        .add_mode(Scene::Map)
        .on_enter_mode(Scene::Battle, "spawn_ships", |_, _| {})
        .on_exit_mode(Scene::Map, "hide_map", |_, _| {});
    assert_eq!(
        app.states().modes().describe(),
        ["exit  Map: hide_map", "enter Battle: spawn_ships"]
    );
}
