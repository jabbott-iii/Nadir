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

//! The modes' tests of `docs/subsystems/scene.md`: the enter and exit
//! systems of a play's start, its changes of mode and its end run in order;
//! no mode changes mid-tick; a pause stops a mode's ticks and not its
//! frames; and a save keeps the mode and the change queued.

use std::panic::{AssertUnwindSafe, catch_unwind};

use nadir_core::time::{Frame, Tick};
use nadir_ecs::{Component, FixedStage, FrameStage, Schedule, World};
use nadir_scene::{
    FromValue, GameState, MAX_MODES, Mode, ModeChange, ModeSystem, ModeSystems, Modes,
    PrefabLibrary, Reflect, ReflectContext, ReflectEnum, ReflectError, ReflectErrorKind,
    ReflectKind, SaveData, SaveError, StateKind, StateMachine, StateSystems, TypeRegistry, Value,
    capture, restore,
};

nadir_scene::reflect_enum! {
    /// What the player of the tests' game does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Battle, Dock }
}

impl Mode for Scene {}

/// What ran, in order, as `name: the mode the game was in`.
#[derive(Default)]
struct Log(Vec<String>);

fn note(world: &World, name: &str) {
    let mode = world.resource::<Modes<Scene>>().mode();
    world
        .resource_mut::<Log>()
        .0
        .push(format!("{name}: {mode:?}"));
}

/// A marker the systems spawn, to see when commands apply.
struct Mark;
impl Component for Mark {}

/// A game in `state`, whose plays start on the map.
fn world(state: GameState) -> World {
    let mut world = World::new();
    world.insert_resource(StateMachine::new(state));
    world.insert_resource(Modes::new(Scene::Map));
    world.insert_resource(Log::default());
    world.register::<Mark>();
    world
}

/// What was noted since this was last asked.
fn log(world: &World) -> Vec<String> {
    std::mem::take(&mut world.resource_mut::<Log>().0)
}

fn set(world: &World, next: Scene) {
    world.resource_mut::<Modes<Scene>>().set(next);
}

fn modes(world: &World) -> Modes<Scene> {
    *world.resource::<Modes<Scene>>()
}

/// What a change says: where from, where to, and whether from a save.
fn told(change: ModeChange<Scene>) -> (Option<Scene>, Option<Scene>, bool) {
    (change.from, change.to, change.restored)
}

/// A mode's system that notes its name, the marks it sees and its change.
macro_rules! hook {
    ($name:literal) => {
        (|world: &World, change: &ModeChange<Scene>| {
            let marks = world.read::<Mark>().len();
            let (from, to) = (change.from, change.to);
            note(
                world,
                &format!(concat!($name, " ({} marks, {:?} to {:?})"), marks, from, to),
            );
        }) as ModeSystem<Scene>
    };
}

/// Notes every enter and exit of every mode.
fn noted() -> ModeSystems<Scene> {
    let mut systems = ModeSystems::new(Scene::Map);
    systems
        .on_enter(Scene::Map, "enter_map", hook!("enter map"))
        .on_exit(Scene::Map, "exit_map", hook!("exit map"))
        .on_enter(Scene::Battle, "enter_battle", hook!("enter battle"))
        .on_exit(Scene::Battle, "exit_battle", hook!("exit battle"))
        .on_enter(Scene::Dock, "enter_dock", hook!("enter dock"))
        .on_exit(Scene::Dock, "exit_dock", hook!("exit dock"));
    systems
}

#[test]
fn a_play_starts_in_the_first_mode_from_none() {
    let mut world = world(GameState::InGame);
    let systems = noted();
    assert!(!modes(&world).in_play());

    let start = systems.apply(&mut world).expect("the start");
    assert_eq!(told(start), (None, Some(Scene::Map), false));
    assert_eq!(log(&world), ["enter map (0 marks, None to Some(Map)): Map"]);
    assert!(modes(&world).in_play());
    assert_eq!(modes(&world).mode(), Scene::Map);
    // Once: nothing is queued, so there is nothing more to do.
    assert_eq!(systems.apply(&mut world), None);
    assert!(log(&world).is_empty());
}

#[test]
fn exits_run_before_enters_each_in_the_order_added_and_their_commands_between() {
    let mut world = world(GameState::InGame);
    let mut systems = ModeSystems::new(Scene::Map);
    systems
        .on_enter(Scene::Battle, "spawn_ships", hook!("spawn_ships"))
        .on_exit(Scene::Map, "hide_map", hook!("hide_map"))
        .on_exit(Scene::Map, "drop_markers", |world, _| {
            note(world, "drop_markers");
            world.commands().spawn().with(Mark);
        })
        .on_enter(Scene::Battle, "show_hud", |world, _| {
            note(world, "show_hud");
            world.commands().spawn().with(Mark);
        })
        .on_enter(Scene::Map, "show_map", hook!("show_map"))
        .on_exit(Scene::Battle, "never", hook!("never"))
        .on_enter(Scene::Dock, "never_too", hook!("never_too"));
    systems.apply(&mut world);
    assert_eq!(log(&world), ["show_map (0 marks, None to Some(Map)): Map"]);

    set(&world, Scene::Battle);
    assert_eq!(modes(&world).mode(), Scene::Map, "queued, not made");
    assert_eq!(modes(&world).queued(), Some(Scene::Battle));
    let made = systems.apply(&mut world).expect("a change");
    assert_eq!(told(made), (Some(Scene::Map), Some(Scene::Battle), false));
    // The exits in the mode they leave, in the order added; their mark
    // applied before the enters, in the new mode; the enters' mark after.
    assert_eq!(
        log(&world),
        [
            "hide_map (0 marks, Some(Map) to Some(Battle)): Map",
            "drop_markers: Map",
            "spawn_ships (1 marks, Some(Map) to Some(Battle)): Battle",
            "show_hud: Battle",
        ]
    );
    assert_eq!(world.read::<Mark>().len(), 2);
    assert!(modes(&world).is(Scene::Battle) && !modes(&world).is(Scene::Map));
    assert_eq!(modes(&world).queued(), None);

    let listed: Vec<String> = systems.describe().map(|s| s.to_string()).collect();
    assert_eq!(
        listed,
        [
            "exit  Map: hide_map",
            "exit  Map: drop_markers",
            "enter Map: show_map",
            "exit  Battle: never",
            "enter Battle: spawn_ships",
            "enter Battle: show_hud",
            "enter Dock: never_too",
        ]
    );
}

fn tick(index: u64) -> Tick {
    Tick {
        index,
        dt: 1.0 / 60.0,
    }
}

#[test]
fn no_mode_changes_mid_tick() {
    let mut world = world(GameState::InGame);
    let mut systems = ModeSystems::new(Scene::Map);
    systems.on_enter(Scene::Battle, "spawn_ships", hook!("spawn_ships"));
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_if(
            FixedStage::Gameplay,
            "meet",
            |world, tick| {
                if tick.index == 1 {
                    set(world, Scene::Battle);
                }
            },
            Modes::tick_condition(Scene::Map),
        )
        .add_fixed_if(
            FixedStage::Cleanup,
            "on_map",
            |world, tick| note(world, &format!("on the map {}", tick.index)),
            Modes::tick_condition(Scene::Map),
        )
        .add_fixed_if(
            FixedStage::Cleanup,
            "in_battle",
            |world, tick| note(world, &format!("in battle {}", tick.index)),
            Modes::tick_condition(Scene::Battle),
        );
    systems.apply(&mut world);

    for index in 0..3 {
        schedule.run_fixed(&mut world, &tick(index));
        if index == 1 {
            // Queued in the tick, and the tick ran on in the mode it began
            // in: its later systems still ran as on the map.
            assert!(modes(&world).is(Scene::Map));
            assert_eq!(modes(&world).queued(), Some(Scene::Battle));
        }
        // Between ticks, as the facade does.
        systems.apply(&mut world);
    }
    assert_eq!(
        log(&world),
        [
            "on the map 0: Map",
            "on the map 1: Map",
            "spawn_ships (0 marks, Some(Map) to Some(Battle)): Battle",
            "in battle 2: Battle",
        ]
    );
}

#[test]
fn the_last_change_queued_wins_and_one_to_the_mode_it_is_in_does_nothing() {
    let mut world = world(GameState::InGame);
    let systems = noted();
    systems.apply(&mut world);
    log(&world);

    set(&world, Scene::Map);
    assert_eq!(systems.apply(&mut world), None);
    assert_eq!(modes(&world).queued(), None);
    assert!(log(&world).is_empty());

    set(&world, Scene::Battle);
    set(&world, Scene::Dock);
    let made = systems.apply(&mut world).expect("a change");
    assert_eq!(told(made), (Some(Scene::Map), Some(Scene::Dock), false));
    assert_eq!(
        log(&world),
        [
            "exit map (0 marks, Some(Map) to Some(Dock)): Map",
            "enter dock (0 marks, Some(Map) to Some(Dock)): Dock",
        ]
    );
}

#[test]
fn a_change_the_systems_of_a_step_queue_waits_for_the_next_call() {
    let mut world = world(GameState::InGame);
    let mut systems = ModeSystems::new(Scene::Map);
    systems
        .on_enter(Scene::Map, "to_battle", |world, _| {
            set(world, Scene::Battle);
        })
        // Back to the map, which the game is still in when this asks.
        .on_exit(Scene::Map, "stay", |world, _| set(world, Scene::Map));
    systems.apply(&mut world);
    assert!(modes(&world).is(Scene::Map), "the start alone");
    assert_eq!(modes(&world).queued(), Some(Scene::Battle));

    systems.apply(&mut world);
    assert!(modes(&world).is(Scene::Battle));
    assert_eq!(modes(&world).queued(), Some(Scene::Map));

    systems.apply(&mut world);
    assert!(modes(&world).is(Scene::Map));
    assert_eq!(modes(&world).queued(), Some(Scene::Battle));
}

#[test]
fn a_play_ends_with_its_modes_exits_and_the_next_starts_in_the_first_mode() {
    let mut world = world(GameState::InGame);
    let systems = noted();
    systems.apply(&mut world);
    set(&world, Scene::Battle);
    systems.apply(&mut world);
    log(&world);

    assert_eq!(systems.end(&mut world), None, "nothing was queued");
    assert_eq!(
        log(&world),
        ["exit battle (0 marks, Some(Battle) to None): Battle"]
    );
    assert_eq!(modes(&world), Modes::new(Scene::Map));
    // No play is on, so there is none to end.
    assert_eq!(systems.end(&mut world), None);
    assert!(log(&world).is_empty());

    let start = systems.apply(&mut world).expect("the next play");
    assert_eq!(told(start), (None, Some(Scene::Map), false));
}

#[test]
fn a_change_queued_as_the_play_ends_is_given_back_and_not_made() {
    let mut world = world(GameState::InGame);
    let mut systems = noted();
    systems.apply(&mut world);
    set(&world, Scene::Battle);
    log(&world);
    assert_eq!(systems.end(&mut world), Some(Scene::Battle));
    assert_eq!(log(&world), ["exit map (0 marks, Some(Map) to None): Map"]);
    assert_eq!(modes(&world), Modes::new(Scene::Map));

    // So is one that an exit system queues.
    systems.on_exit(Scene::Map, "to_dock", |world, _| set(world, Scene::Dock));
    systems.apply(&mut world);
    assert_eq!(systems.end(&mut world), Some(Scene::Dock));
    assert_eq!(modes(&world), Modes::new(Scene::Map));
}

#[test]
fn ending_where_no_play_is_on_gives_back_a_mode_chosen_and_drops_a_saves() {
    let mut world = world(GameState::MainMenu);
    let systems = noted();
    let asked = |world: &mut World| {
        let asked = systems.end(world);
        assert_eq!(modes(world), Modes::new(Scene::Map));
        asked
    };
    assert_eq!(asked(&mut world), None, "the game asked for none");
    // The first mode too, where the game asked for it.
    for mode in [Scene::Map, Scene::Battle] {
        set(&world, mode);
        assert_eq!(asked(&mut world), Some(mode));
        assert_eq!(asked(&mut world), None, "once");
    }
    // One given to a new `Modes` is where the next play starts, and not one
    // that the game asked for.
    world.insert_resource(Modes::new(Scene::Dock));
    assert_eq!(asked(&mut world), None);

    // A save's mode, and the change that it kept, are the save's to ask for.
    let restore = |world: &mut World| {
        let value = object(&[("mode", string("Battle")), ("queued", string("Dock"))]);
        load(&save_with(value), world).expect("a load");
        world.resource_mut::<Modes<Scene>>().mark_restored();
    };
    restore(&mut world);
    assert_eq!(asked(&mut world), None);
    restore(&mut world);
    set(&world, Scene::Battle);
    assert_eq!(asked(&mut world), Some(Scene::Battle));
    // The next play is none of the save's.
    world.insert_resource(StateMachine::new(GameState::InGame));
    let start = systems.apply(&mut world).expect("the start");
    assert_eq!(told(start), (None, Some(Scene::Map), false));
    assert_eq!(log(&world), ["enter map (0 marks, None to Some(Map)): Map"]);
}

#[test]
fn a_change_asked_for_along_with_a_state_that_ends_the_play_waits_for_it() {
    for (next, leaves) in [
        (GameState::Loading("field".into()), true),
        (GameState::MainMenu, true),
        (GameState::Boot, true),
        (GameState::Paused, false),
        (GameState::InGame, false),
    ] {
        let mut world = world(GameState::InGame);
        let systems = noted();
        systems.apply(&mut world);
        log(&world);
        set(&world, Scene::Battle);
        world.resource_mut::<StateMachine>().set(next.clone());
        let before = |world: &mut World| note(world, "before");
        if leaves {
            assert_eq!(systems.apply_with(&mut world, before), None, "{next}");
            assert!(log(&world).is_empty(), "{next}");
            // Left for it, the play gives the change back.
            assert_eq!(systems.end(&mut world), Some(Scene::Battle), "{next}");
        } else {
            let made = systems.apply_with(&mut world, before).expect("a change");
            assert_eq!(told(made), (Some(Scene::Map), Some(Scene::Battle), false));
        }
    }
}

#[test]
fn a_play_that_the_game_is_to_leave_as_it_comes_to_it_never_starts() {
    for (next, leaves) in [
        (GameState::Loading("field".into()), true),
        (GameState::MainMenu, true),
        (GameState::Paused, false),
    ] {
        let mut world = world(GameState::InGame);
        let systems = noted();
        set(&world, Scene::Dock);
        // As the enter systems of `InGame` may ask, before the play starts.
        world.resource_mut::<StateMachine>().set(next.clone());
        let start = systems.apply(&mut world).map(told);
        if leaves {
            assert_eq!(start, None, "{next}");
            assert!(!modes(&world).in_play(), "{next}");
            // The mode is still the one that the game asked for.
            assert_eq!(systems.end(&mut world), Some(Scene::Dock), "{next}");
            assert!(log(&world).is_empty(), "{next}");
        } else {
            assert_eq!(start, Some((None, Some(Scene::Dock), false)), "{next}");
        }
    }
}

#[test]
fn while_no_play_is_on_a_mode_is_chosen_at_once_and_no_system_runs() {
    let mut world = world(GameState::MainMenu);
    let systems = noted();
    set(&world, Scene::Battle);
    assert!(modes(&world).is(Scene::Battle) && !modes(&world).in_play());
    assert_eq!(modes(&world).queued(), None);
    for state in [
        GameState::Boot,
        GameState::MainMenu,
        GameState::Loading("field".into()),
    ] {
        world.insert_resource(StateMachine::new(state));
        assert_eq!(systems.apply(&mut world), None);
    }
    assert!(log(&world).is_empty());

    world.insert_resource(StateMachine::new(GameState::InGame));
    let start = systems.apply(&mut world).expect("the start");
    assert_eq!(told(start), (None, Some(Scene::Battle), false));
    assert_eq!(
        log(&world),
        ["enter battle (0 marks, None to Some(Battle)): Battle"]
    );
}

#[test]
fn a_mode_changes_while_the_game_is_paused_and_not_once_it_is_out_of_play() {
    let mut world = world(GameState::Paused);
    let systems = noted();
    let start = systems.apply(&mut world).expect("a play may start paused");
    assert_eq!(told(start), (None, Some(Scene::Map), false));
    set(&world, Scene::Battle);
    let made = systems.apply(&mut world).expect("a change");
    assert_eq!(told(made), (Some(Scene::Map), Some(Scene::Battle), false));

    // A caller that left the play without ending it: the change waits.
    set(&world, Scene::Dock);
    world.insert_resource(StateMachine::new(GameState::MainMenu));
    assert_eq!(systems.apply(&mut world), None);
    assert!(modes(&world).is(Scene::Battle));
    assert_eq!(modes(&world).queued(), Some(Scene::Dock));
}

#[test]
fn what_a_step_must_do_first_runs_once_it_is_sure_and_before_its_systems() {
    let mut world = world(GameState::InGame);
    let systems = noted();
    let before = |world: &mut World| note(world, "before");

    systems.apply_with(&mut world, before);
    assert_eq!(
        log(&world),
        ["before: Map", "enter map (0 marks, None to Some(Map)): Map"]
    );
    // No change, or one to the mode the game is in: nothing to do first.
    systems.apply_with(&mut world, before);
    set(&world, Scene::Map);
    systems.apply_with(&mut world, before);
    assert!(log(&world).is_empty());

    set(&world, Scene::Battle);
    systems.apply_with(&mut world, before);
    assert_eq!(
        log(&world),
        [
            "before: Map",
            "exit map (0 marks, Some(Map) to Some(Battle)): Map",
            "enter battle (0 marks, Some(Map) to Some(Battle)): Battle",
        ]
    );
}

#[test]
fn a_pause_stops_a_modes_ticks_and_not_its_frames() {
    // For each state, whether the tick systems and the frame systems of the
    // mode the game is in run, once its play has started in `InGame`.
    for (state, ticks, frames) in [
        (GameState::InGame, true, true),
        (GameState::Paused, false, true),
    ] {
        let mut world = world(GameState::InGame);
        set(&world, Scene::Battle);
        noted().apply(&mut world);
        world.insert_resource(StateMachine::new(state.clone()));
        for &mode in Scene::ALL {
            let on = mode == Scene::Battle;
            assert_eq!(
                Modes::tick_condition(mode)(&world),
                on && ticks,
                "the ticks of {mode:?} in {state}"
            );
            assert_eq!(
                Modes::frame_condition(mode)(&world),
                on && frames,
                "the frames of {mode:?} in {state}"
            );
        }
    }
    // With no play on, none run, even in the mode the next starts in.
    for state in [GameState::MainMenu, GameState::InGame] {
        let world = world(state);
        for &mode in Scene::ALL {
            assert!(!Modes::tick_condition(mode)(&world));
            assert!(!Modes::frame_condition(mode)(&world));
        }
    }
}

#[test]
fn a_schedules_systems_run_by_a_modes_conditions() {
    let mut world = world(GameState::InGame);
    let mut schedule = Schedule::new();
    schedule
        .add_fixed_if(
            FixedStage::Gameplay,
            "tick",
            |world, _| note(world, "tick"),
            Modes::tick_condition(Scene::Map),
        )
        .add_frame_if(
            FrameStage::Ui,
            "frame",
            |world, _| note(world, "frame"),
            Modes::frame_condition(Scene::Map),
        );
    let frame = Frame {
        dt: 0.016,
        alpha: 0.0,
    };
    let run = |world: &mut World| {
        schedule.run_fixed(world, &tick(0));
        schedule.run_frame(world, &frame);
    };
    run(&mut world);
    assert!(log(&world).is_empty(), "before the play starts");
    noted().apply(&mut world);
    log(&world);
    run(&mut world);
    assert_eq!(log(&world), ["tick: Map", "frame: Map"]);
}

nadir_scene::reflect_enum! {
    /// As many modes as a game may have.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Full {
        M00, M01, M02, M03, M04, M05, M06, M07, M08, M09, M10, M11, M12, M13, M14, M15,
        M16, M17, M18, M19, M20, M21, M22, M23, M24, M25, M26, M27, M28, M29, M30, M31,
    }
}

impl Mode for Full {}

nadir_scene::reflect_enum! {
    /// One more.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum TooMany {
        M00, M01, M02, M03, M04, M05, M06, M07, M08, M09, M10, M11, M12, M13, M14, M15,
        M16, M17, M18, M19, M20, M21, M22, M23, M24, M25, M26, M27, M28, M29, M30, M31,
        M32,
    }
}

impl Mode for TooMany {}

#[test]
fn each_of_32_modes_has_run_conditions_of_its_own() {
    assert_eq!(Full::ALL.len(), MAX_MODES);
    let mut world = World::new();
    world.insert_resource(StateMachine::new(GameState::InGame));
    for &on in Full::ALL {
        world.insert_resource(Modes::new(on));
        ModeSystems::new(Full::M00).apply(&mut world);
        for &mode in Full::ALL {
            assert_eq!(Modes::tick_condition(mode)(&world), mode == on);
            assert_eq!(Modes::frame_condition(mode)(&world), mode == on);
        }
    }
}

/// What `f` panics with.
fn panic_of(f: impl FnOnce()) -> String {
    let payload = catch_unwind(AssertUnwindSafe(f)).expect_err("a panic");
    payload
        .downcast_ref::<String>()
        .cloned()
        .unwrap_or_default()
}

#[test]
fn a_33rd_mode_is_refused() {
    let expected = "`TooMany` has 33 modes: a game has at most 32";
    // Of any of the modes, not only the one that is too many.
    assert_eq!(
        panic_of(|| {
            ModeSystems::new(TooMany::M00);
        }),
        expected
    );
    assert_eq!(
        panic_of(|| {
            Modes::tick_condition(TooMany::M00);
        }),
        expected
    );
    assert_eq!(
        panic_of(|| {
            Modes::frame_condition(TooMany::M32);
        }),
        expected
    );
}

#[test]
fn a_mode_system_that_borrows_wrongly_is_named_in_the_panic() {
    let mut world = world(GameState::InGame);
    let mut systems = ModeSystems::new(Scene::Map);
    systems.on_enter(Scene::Map, "greedy", |world, _| {
        let _log = world.resource_mut::<Log>();
        let _again = world.resource::<Log>();
    });
    let message = panic_of(|| {
        systems.apply(&mut world);
    });
    assert!(message.contains("(system `greedy`)"), "{message}");
}

#[test]
fn a_play_ends_before_the_state_it_is_in_is_left_and_starts_after_it_is_entered() {
    let mut world = world(GameState::MainMenu);
    let mut states = StateSystems::new();
    for kind in StateKind::ALL {
        states
            .on_enter(kind, "enter_state", |world, transition| {
                note(world, &format!("enter {}", transition.to));
            })
            .on_exit(kind, "exit_state", |world, transition| {
                let from = transition.from.as_ref().expect("a state is left");
                note(world, &format!("exit {from}"));
            });
    }
    let systems = noted();
    // Between ticks, as the facade does.
    let step = |world: &mut World, next: GameState| {
        world.resource_mut::<StateMachine>().set(next);
        states.apply_with(world, |world, transition| {
            if !transition.to.kind().in_play() {
                systems.end(world);
            }
        });
        systems.apply(world);
        log(world)
    };
    states.apply(&mut world);
    assert_eq!(log(&world), ["enter MainMenu: Map"]);
    assert_eq!(
        step(&mut world, GameState::InGame),
        [
            "exit MainMenu: Map",
            "enter InGame: Map",
            "enter map (0 marks, None to Some(Map)): Map",
        ]
    );
    // A pause is a part of the play: no mode is left or entered.
    assert_eq!(
        step(&mut world, GameState::Paused),
        ["exit InGame: Map", "enter Paused: Map"]
    );
    assert_eq!(
        step(&mut world, GameState::InGame),
        ["exit Paused: Map", "enter InGame: Map"]
    );
    step(&mut world, GameState::Paused);
    assert_eq!(
        step(&mut world, GameState::MainMenu),
        [
            "exit map (0 marks, Some(Map) to None): Map",
            "exit Paused: Map",
            "enter MainMenu: Map",
        ]
    );
}

#[test]
fn the_play_that_goes_on_from_a_save_says_so_once() {
    let mut world = world(GameState::MainMenu);
    let systems = noted();
    // The game may choose the mode of the save's world itself.
    set(&world, Scene::Dock);
    assert!(!modes(&world).is_restored());
    world.resource_mut::<Modes<Scene>>().mark_restored();
    assert!(modes(&world).is_restored() && !modes(&world).in_play());
    assert!(modes(&world).is(Scene::Dock));
    world.insert_resource(StateMachine::new(GameState::InGame));
    let start = systems.apply(&mut world).expect("the start");
    assert_eq!(told(start), (None, Some(Scene::Dock), true));

    // Once: neither a change, nor the play's end, nor the next play. And
    // nothing is restored into a play that is on.
    world.resource_mut::<Modes<Scene>>().mark_restored();
    assert!(modes(&world).in_play() && !modes(&world).is_restored());
    set(&world, Scene::Battle);
    let made = systems.apply(&mut world).expect("a change");
    assert_eq!(told(made), (Some(Scene::Dock), Some(Scene::Battle), false));
    let mut ends = ModeSystems::new(Scene::Map);
    ends.on_exit(Scene::Battle, "told", |world, change| {
        note(world, &format!("{:?}", told(*change)));
    });
    ends.end(&mut world);
    assert!(log(&world).contains(&"(Some(Battle), None, false): Battle".to_string()));
    let next = systems.apply(&mut world).expect("the next play");
    assert_eq!(told(next), (None, Some(Scene::Map), false));
}

#[test]
fn a_mode_asked_for_once_a_save_is_restored_starts_a_play_of_its_own() {
    // Even the mode that the save is in: a new game, in the save's place.
    for mode in [Scene::Battle, Scene::Map] {
        let mut world = world(GameState::MainMenu);
        let in_battle = save_with(object(&[("mode", string("Battle"))]));
        load(&in_battle, &mut world).expect("a load");
        world.resource_mut::<Modes<Scene>>().mark_restored();
        set(&world, mode);
        assert!(modes(&world).is(mode) && !modes(&world).is_restored());
        world.insert_resource(StateMachine::new(GameState::InGame));
        let start = noted().apply(&mut world).expect("the start");
        assert_eq!(told(start), (None, Some(mode), false));
    }
}

// -- saves ---------------------------------------------------------------------

/// The game's types: its modes, saved.
fn types() -> TypeRegistry {
    let mut registry = TypeRegistry::new();
    registry.register_saved_resource::<Modes<Scene>>();
    registry
}

/// The save of `world`.
fn save(world: &World) -> SaveData {
    capture(world, &types(), &mut ReflectContext::new("test")).expect("a save")
}

/// A save whose modes are `value`.
fn save_with(value: Value) -> SaveData {
    let mut data = SaveData::new(1);
    data.globals.push(("Scene".to_string(), value));
    data
}

/// Puts `data` into `world`.
fn load(data: &SaveData, world: &mut World) -> Result<(), SaveError> {
    let library = PrefabLibrary::new();
    let mut cx = ReflectContext::new("slot1.ksav");
    restore(data, world, &types(), &library, &mut cx)?;
    world.apply_commands();
    Ok(())
}

fn string(text: &str) -> Value {
    Value::String(text.to_string())
}

fn object(members: &[(&str, Value)]) -> Value {
    let members = members.iter().cloned();
    Value::Object(members.map(|(name, it)| (name.to_string(), it)).collect())
}

#[test]
fn a_save_keeps_the_mode_and_the_change_queued() {
    let mut first = world(GameState::InGame);
    let systems = noted();
    set(&first, Scene::Battle);
    systems.apply(&mut first);
    let in_battle = save(&first);
    assert_eq!(
        in_battle.globals,
        [(
            "Scene".to_string(),
            object(&[("mode", string("Battle")), ("queued", Value::Null)])
        )]
    );
    set(&first, Scene::Dock);
    let leaving = save(&first);
    assert_eq!(
        leaving.globals,
        [(
            "Scene".to_string(),
            object(&[("mode", string("Battle")), ("queued", string("Dock"))])
        )]
    );

    // Loaded into another run, which starts in the saved mode, and then
    // makes the change that the save caught.
    let mut second = world(GameState::InGame);
    load(&leaving, &mut second).expect("a load");
    assert!(modes(&second).is(Scene::Battle) && !modes(&second).in_play());
    assert_eq!(modes(&second).queued(), Some(Scene::Dock));
    second.resource_mut::<Modes<Scene>>().mark_restored();
    let start = systems.apply(&mut second).expect("the start");
    assert_eq!(told(start), (None, Some(Scene::Battle), true));
    let made = systems.apply(&mut second).expect("the change");
    assert_eq!(told(made), (Some(Scene::Battle), Some(Scene::Dock), false));

    // A mode chosen once the save is loaded takes the place of both.
    let mut third = world(GameState::MainMenu);
    load(&leaving, &mut third).expect("a load");
    set(&third, Scene::Map);
    let chosen = modes(&third);
    assert_eq!((chosen.mode(), chosen.queued()), (Scene::Map, None));
}

#[test]
fn a_save_without_modes_leaves_the_mode_as_it_was() {
    let mut world = world(GameState::MainMenu);
    set(&world, Scene::Dock);
    let before = modes(&world);
    load(&SaveData::new(1), &mut world).expect("a load");
    assert!(before.is(Scene::Dock));
    assert_eq!(modes(&world), before);
}

#[test]
fn a_save_whose_mode_does_not_read_fails_and_changes_nothing() {
    let refused = |value: Value| {
        let mut world = world(GameState::MainMenu);
        set(&world, Scene::Dock);
        let before = modes(&world);
        let Err(SaveError::Reflect(error)) = load(&save_with(value), &mut world) else {
            panic!("the value was not refused");
        };
        assert_eq!(modes(&world), before);
        (error.path, error.kind)
    };
    let unknown = |found: &str| ReflectErrorKind::UnknownVariant {
        type_name: "Scene",
        found: found.to_string(),
        variants: &["Map", "Battle", "Dock"],
    };
    assert_eq!(
        refused(object(&[("mode", string("Space"))])),
        ("globals.Scene.mode".to_string(), unknown("Space"))
    );
    assert_eq!(
        refused(object(&[
            ("mode", string("Map")),
            ("queued", string("Space"))
        ])),
        ("globals.Scene.queued".to_string(), unknown("Space"))
    );
    assert_eq!(
        refused(object(&[("queued", string("Map"))])),
        (
            "globals.Scene".to_string(),
            ReflectErrorKind::MissingField { field: "mode" }
        )
    );
    assert_eq!(
        refused(string("Map")),
        (
            "globals.Scene".to_string(),
            ReflectErrorKind::Expected {
                expected: "an object",
                found: "a string",
            }
        )
    );
}

#[test]
fn modes_read_back_what_they_wrote_and_warn_of_a_member_they_do_not_know() {
    let mut cx = ReflectContext::new("slot1.ksav");
    let mut written = Modes::new(Scene::Battle);
    assert_eq!(written.type_name(), "Scene");
    assert_eq!(written.kind(), ReflectKind::Primitive);
    assert!(written.fields().is_empty());
    assert!(written.field(0).is_none() && written.field_mut(0).is_none());
    let value = written.to_value(&mut cx);
    assert_eq!(Modes::<Scene>::from_value(&value, &mut cx), Ok(written));
    let mut applied = Modes::new(Scene::Map);
    applied.apply_value(&value, &mut cx).expect("its own value");
    assert_eq!(applied, written);
    assert!(cx.warnings().is_empty());

    // Written without `queued`, nothing is; and a member that it does not
    // know is a warning.
    let value = object(&[("mode", string("Battle")), ("since", Value::Int(3))]);
    assert_eq!(Modes::<Scene>::from_value(&value, &mut cx), Ok(written));
    let warned: Vec<String> = cx.warnings().iter().map(|it| it.to_string()).collect();
    assert_eq!(warned.len(), 1);
    assert!(warned[0].contains("`since`"), "{warned:?}");

    let error: Result<(), ReflectError> = applied.apply_value(&Value::Null, &mut cx);
    assert!(error.is_err());
    assert_eq!(applied, written, "an error changes nothing");
}
