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

//! The tests of the sound held while the world stands still: a game whose
//! mixer the test renders, a frame of sound after each frame.

use std::f32::consts::FRAC_1_SQRT_2;
use std::fs;
use std::time::Duration;

use nadir_assets::{AssetServer, Handle};
use nadir_audio::{PlayParams, Sound};
use nadir_core::Vec2;
use nadir_core::time::{Frame, Tick};
use nadir_ecs::{Entity, Events, FixedStage, FrameStage};
use nadir_scene::{LevelId, Mode, Modes, SaveIds, Transition};

use super::*;
use crate::level::tests::files as level_files;
use crate::sound::tests::{Game, RATE, TICK};
use crate::{App, AudioEmitter, Config, Group, Groups, SaveEvent, Saves, SimSpeed, Transform};

/// How loud the sound of each bus is in these tests: each is twice the last,
/// so that what is heard tells which of them play.
const LEVELS: [(Bus, f32); 4] = [
    (Bus::Ui, 0.04),
    (Bus::Sfx, 0.08),
    (Bus::Ambience, 0.16),
    (Bus::Music, 0.32),
];

/// The three buses of [`LEVELS`] that voices play on.
const VOICES: [Bus; 3] = [Bus::Ui, Bus::Sfx, Bus::Ambience];

/// Every bus of [`LEVELS`].
const ALL: [Bus; 4] = [Bus::Ui, Bus::Sfx, Bus::Ambience, Bus::Music];

/// Those that play on while the others are held.
const FREE: [Bus; 2] = [Bus::Ui, Bus::Music];

/// The frames of one tick that a bus takes to fall silent, or to rise.
const FADE: usize = 3;

/// The sounds of [`VOICES`], a second each: a resource, for systems to play.
struct Sounds([Handle<Sound>; 3]);

/// Plays the sound of `bus` at `at`, as an entity's emitter or on its own.
fn play(world: &World, bus: Bus, looped: bool) {
    let index = VOICES.iter().position(|&voice| voice == bus);
    let sound = world.resource::<Sounds>().0[index.expect("a bus of voices")];
    let params = PlayParams {
        bus,
        looped,
        ..PlayParams::default()
    };
    let assets = world.resource::<AssetServer>();
    world.resource::<Audio>().play(&assets, sound, params);
}

/// A game around `app` that has the [`Sounds`].
fn game(app: App) -> Game {
    let mut game = Game::of(app);
    let sounds = [0, 1, 2].map(|index| {
        let (_, level) = LEVELS[index];
        game.constant(&format!("audio/{index}.kpcm"), level)
    });
    game.app.world_mut().insert_resource(Sounds(sounds));
    game
}

/// One in which a sound loops on each bus, the music's a track.
fn band(app: App) -> Game {
    let mut game = game(app);
    let song = vec![(LEVELS[3].1 * 32768.0) as i16; RATE as usize];
    let song = game.track("audio/music/song.qoa", &song);
    let world = game.app.world();
    for bus in VOICES {
        play(world, bus, true);
    }
    let assets = world.resource::<AssetServer>();
    world.resource::<Audio>().play_music(&assets, song, 0);
    drop(assets);
    assert_eq!(heard(&game.frames(FADE)), ALL);
    game
}

/// An app that starts in [`GameState::InGame`].
fn in_game() -> App {
    App::new(Config::default()).insert_resource(StateMachine::new(GameState::InGame))
}

/// The buses whose sounds are heard at the end of `out`, none of them in a
/// fade.
#[track_caller]
fn heard(out: &[f32]) -> Vec<Bus> {
    let found = out[out.len() - 2];
    // A voice at the center is as loud to each side as the pan law has it.
    let level = |index: usize| {
        let (bus, level) = LEVELS[index];
        if bus == Bus::Music {
            level
        } else {
            level * FRAC_1_SQRT_2
        }
    };
    let sets = (0..16_usize).map(|set| (0..4).filter(move |index| set >> index & 1 == 1));
    for set in sets {
        let sum: f32 = set.clone().map(level).sum();
        if (sum - found).abs() < 2e-3 {
            return set.map(|index| LEVELS[index].0).collect();
        }
    }
    panic!("{found} is no sum of the levels: a bus is in a fade, or a sound plays twice");
}

fn go(app: &App, state: GameState) {
    app.world().resource_mut::<StateMachine>().set(state);
}

fn set_speed(app: &App, speed: f32) {
    app.world().resource_mut::<SimSpeed>().0 = speed;
}

nadir_scene::reflect_enum! {
    /// The modes of a game that has some.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Battle }
}

impl Mode for Scene {}

fn to_battle(app: &App) {
    let mut modes = app.world().resource_mut::<Modes<Scene>>();
    modes.set(Scene::Battle);
}

/// Something done to a game between two frames.
type Change = fn(&App);

/// What a case adds to the app it runs in.
type With = fn(App) -> App;

/// Each thing that stops the world, or runs it ahead, and what lets it go
/// on.
const CAUSES: [(&str, Change, Change); 3] = [
    (
        "a speed of 0",
        |app| set_speed(app, 0.0),
        |app| set_speed(app, 1.0),
    ),
    (
        "the state Paused",
        |app| go(app, GameState::Paused),
        |app| go(app, GameState::InGame),
    ),
    (
        "a fast-forward",
        |app| {
            let mut forward = app.world().resource_mut::<FastForward>();
            forward.start(u64::MAX, Duration::ZERO);
        },
        |app| app.world().resource_mut::<FastForward>().stop(),
    ),
];

#[test]
fn the_effects_and_the_ambience_are_held_by_default() {
    let buses = PausedBuses::default();
    assert_eq!(
        Bus::ALL.map(|bus| (bus, buses.get(bus))),
        [
            (Bus::Music, false),
            (Bus::Sfx, true),
            (Bus::Ui, false),
            (Bus::Ambience, true),
        ]
    );
    let app = App::new(Config::default());
    assert_eq!(*app.world().resource::<PausedBuses>(), buses);
}

#[test]
fn each_bus_is_added_and_taken_out_on_its_own() {
    for bus in Bus::ALL {
        let mut buses = PausedBuses::NONE;
        buses.set(bus, true);
        for other in Bus::ALL {
            assert_eq!(buses.get(other), other == bus, "{bus:?}, {other:?}");
        }
        buses.set(bus, false);
        assert_eq!(buses, PausedBuses::NONE, "{bus:?}");
    }
}

#[test]
fn whatever_stops_the_world_holds_the_effects_and_the_ambience_alone() {
    for (cause, stop, go_on) in CAUSES {
        let mut game = band(in_game());
        stop(&game.app);
        // From the frame after, over 50 ms.
        assert_eq!(heard(&game.frames(FADE)), FREE, "{cause}");
        assert_eq!(heard(&game.frames(100)), FREE, "{cause}");
        go_on(&game.app);
        assert_eq!(heard(&game.frames(FADE)), ALL, "{cause}");
        assert_eq!(game.stats().dropped, 0, "{cause}");
    }
}

#[test]
fn a_sound_goes_on_from_the_sample_it_was_held_at() {
    for (cause, stop, go_on) in CAUSES {
        let mut game = game(in_game());
        play(game.app.world(), Bus::Sfx, false);
        game.frames(15);
        stop(&game.app);
        // It plays on as it falls silent: 18 of its 60 frames.
        game.frames(FADE + 200);
        assert_eq!(game.stats().active_voices, 1, "{cause}");
        go_on(&game.app);
        game.frames(42);
        assert_eq!(game.stats().active_voices, 1, "{cause}");
        game.frame();
        assert_eq!(game.stats().active_voices, 0, "{cause}");
    }
}

#[test]
fn what_starts_on_a_held_bus_is_left_out_unless_it_loops() {
    for (cause, stop, go_on) in CAUSES {
        let mut game = game(in_game());
        game.frames(5);
        stop(&game.app);
        game.frame();
        // An effect played once, and one of an entity; then the ambience,
        // which loops, the same way.
        let [_, effect, loops] = game.app.world().resource::<Sounds>().0;
        play(game.app.world(), Bus::Sfx, false);
        game.spawn(Vec2::ZERO, AudioEmitter::new(effect, PlayParams::default()));
        game.frame();
        assert_eq!(game.stats().active_voices, 0, "{cause}");
        game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
        assert_eq!(heard(&game.frames(10)), [], "{cause}");
        go_on(&game.app);
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience], "{cause}");
        assert_eq!(game.stats().active_voices, 1, "{cause}");
    }
}

#[test]
fn the_effects_of_a_fast_forward_s_ticks_are_left_out_and_fill_no_queue() {
    fn shoot(world: &World, _: &Tick) {
        play(world, Bus::Sfx, false);
    }
    let app = in_game().add_fixed_system(FixedStage::Gameplay, "shoot", shoot);
    let mut game = game(app);
    // Twice what the queue holds, in one frame.
    game.app.fast_forward(2_048, Duration::MAX);
    assert_eq!(heard(&game.frame()), []);
    let stats = game.stats();
    assert_eq!((stats.active_voices, stats.dropped), (0, 0));
    // The next live tick's is heard.
    game.frame();
    assert_eq!(game.stats().active_voices, 1);
}

#[test]
fn a_fast_forward_holds_the_sound_only_where_its_ticks_run() {
    // In a menu, it waits for the game to play.
    let menu = StateMachine::new(GameState::MainMenu);
    let mut game = band(App::new(Config::default()).insert_resource(menu));
    game.app.fast_forward(u64::MAX, Duration::ZERO);
    for frame in 0..10 {
        assert_eq!(heard(&game.frame()), ALL, "frame {frame}");
    }
    assert!(game.app.world().resource::<FastForward>().is_running());
}

#[test]
fn a_transition_that_ends_a_fast_forward_is_heard() {
    fn enter(world: &World, _: &Transition) {
        play(world, Bus::Sfx, false);
    }
    // Its ticks run in `Boot`, which the game leaves.
    let mut game = game(App::new(Config::default()).on_enter(StateKind::InGame, "enter", enter));
    game.app.fast_forward(u64::MAX, Duration::ZERO);
    game.frames(5);
    go(&game.app, GameState::InGame);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Sfx]);
    assert!(!game.app.world().resource::<FastForward>().is_running());
}

#[test]
fn a_change_of_mode_that_ends_a_fast_forward_is_heard() {
    let app = in_game()
        .add_mode(Scene::Map)
        .on_exit_mode(Scene::Map, "close", |world, _| {
            play(world, Bus::Ambience, false)
        })
        .on_enter_mode(Scene::Battle, "horn", |world, _| {
            play(world, Bus::Sfx, false)
        });
    let mut game = game(app);
    game.app.fast_forward(u64::MAX, Duration::ZERO);
    game.frames(5);
    to_battle(&game.app);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Sfx, Bus::Ambience]);
    assert!(!game.app.world().resource::<FastForward>().is_running());
}

#[test]
fn what_a_mode_s_systems_play_in_a_pause_is_heard_on_the_menu_s_buses_alone() {
    let app = in_game()
        .add_mode(Scene::Map)
        .on_enter_mode(Scene::Battle, "horn", |world, _| {
            play(world, Bus::Sfx, false);
            play(world, Bus::Ui, false);
        });
    let mut game = game(app);
    game.frame();
    // The pause comes first, and then the battle.
    go(&game.app, GameState::Paused);
    to_battle(&game.app);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui]);
    assert!(
        game.app
            .world()
            .resource::<Modes<Scene>>()
            .is(Scene::Battle)
    );
    go(&game.app, GameState::InGame);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui]);
}

#[test]
fn a_loop_that_a_change_of_mode_takes_away_is_not_heard_as_a_fast_forward_ends() {
    for with in [
        |app: App| app.on_exit_mode(Scene::Map, "clear", |world, _| clear_emitters(world)),
        |app: App| app.on_enter_mode(Scene::Battle, "clear", |world, _| clear_emitters(world)),
        |app: App| {
            app.on_enter_mode(Scene::Battle, "sleep", |world, _| {
                world.resource_mut::<Groups>().sleep(Group::MAIN);
            })
        },
        |app: App| {
            app.on_enter_mode(Scene::Battle, "unload", |world, _| {
                world.resource_mut::<Groups>().unload(Group::MAIN);
            })
        },
    ] {
        let mut game = game(with(in_game().add_mode(Scene::Map)));
        let [_, _, loops] = game.app.world().resource::<Sounds>().0;
        game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
        game.app.fast_forward(u64::MAX, Duration::ZERO);
        assert_eq!(heard(&game.frames(10)), []);
        assert_eq!(game.stats().active_voices, 1);
        to_battle(&game.app);
        assert_silent(&mut game, "a change of mode");
        assert_eq!(game.stats().active_voices, 0);
    }
}

nadir_scene::reflect_enum! {
    /// The modes of a game that goes through one to the next.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Chain { Map, Briefing, Battle }
}

impl Mode for Chain {}

/// Has the engine hold the sound of a game in play.
type Hold = fn(&mut App);

#[test]
fn a_loop_that_the_second_of_two_changes_takes_away_is_not_heard() {
    let holds: [(&str, Hold); 2] = [
        ("a fast-forward that the first change ends", |app| {
            app.fast_forward(u64::MAX, Duration::ZERO);
        }),
        ("a stop that the first change's systems end", |app| {
            set_speed(app, 0.0);
        }),
    ];
    for (held_by, hold) in holds {
        let app = in_game()
            .add_mode(Chain::Map)
            .on_enter_mode(Chain::Briefing, "skip", |world, _| {
                world.resource_mut::<SimSpeed>().0 = 1.0;
                world.resource_mut::<Modes<Chain>>().set(Chain::Battle);
            })
            .on_enter_mode(Chain::Battle, "clear", |world, _| clear_emitters(world));
        let mut game = game(app);
        let [_, _, loops] = game.app.world().resource::<Sounds>().0;
        game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
        hold(&mut game.app);
        assert_eq!(heard(&game.frames(10)), [], "{held_by}");
        let world = game.app.world();
        world.resource_mut::<Modes<Chain>>().set(Chain::Briefing);
        assert_silent(&mut game, held_by);
        assert_eq!(game.stats().active_voices, 0, "{held_by}");
    }
}

#[test]
fn a_loop_that_the_last_of_a_chain_of_changes_takes_away_is_not_heard() {
    /// As play goes on after a pause: on to `next`.
    fn on_to(world: &World, transition: &Transition, next: GameState) {
        if transition.from == Some(GameState::Paused) {
            world.resource_mut::<StateMachine>().set(next);
        }
    }
    let pause: Hold = |app| go(app, GameState::Paused);
    let go_on: Change = |app| go(app, GameState::InGame);
    let forward: Hold = |app| app.fast_forward(u64::MAX, Duration::ZERO);
    // What holds the sound, what ends that and asks for the next change, and
    // what has the first change made.
    let chains: [(&str, Hold, With, Change); 3] = [
        (
            "from a pause through play to the main menu",
            pause,
            |app| {
                app.on_enter(StateKind::InGame, "quit", |world, transition| {
                    on_to(world, transition, GameState::MainMenu);
                })
                .on_enter(StateKind::MainMenu, "clear", clear)
            },
            go_on,
        ),
        (
            "from a pause through play to the start",
            pause,
            |app| {
                app.on_enter(StateKind::InGame, "restart", |world, transition| {
                    on_to(world, transition, GameState::Boot);
                })
                .on_enter(StateKind::Boot, "clear", clear)
            },
            go_on,
        ),
        (
            "from a fast-forward through a mode to the main menu",
            forward,
            |app| {
                app.add_mode(Scene::Map)
                    .on_enter_mode(Scene::Battle, "quit", |world, _| {
                        let mut state = world.resource_mut::<StateMachine>();
                        state.set(GameState::MainMenu);
                    })
                    .on_enter(StateKind::MainMenu, "clear", clear)
            },
            to_battle,
        ),
    ];
    for (chain, hold, with, go_on) in chains {
        let mut game = game(with(in_game()));
        let [_, _, loops] = game.app.world().resource::<Sounds>().0;
        game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience], "{chain}");
        hold(&mut game.app);
        assert_eq!(heard(&game.frames(10)), [], "{chain}");
        assert_eq!(game.stats().active_voices, 1, "{chain}");
        go_on(&game.app);
        assert_silent(&mut game, chain);
        assert_eq!(game.stats().active_voices, 0, "{chain}");
    }
}

#[test]
fn a_loop_that_a_save_loaded_as_a_pause_ends_takes_away_is_not_heard() {
    let folder = std::env::temp_dir().join(format!("nadir-held-chain-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    // In a game with modes, whose play starts again, and in one without.
    let games: [(&str, With); 2] = [
        ("with modes", |app| app.add_mode(Scene::Map)),
        ("without", |app| app),
    ];
    for (which, with) in games {
        // The pause menu's "Try again".
        let app = with(in_game()).on_enter(StateKind::InGame, "try_again", |world, transition| {
            if transition.from == Some(GameState::Paused) {
                world.resource_mut::<Saves>().load("one");
            }
        });
        let mut game = game(app);
        let world = game.app.world();
        world.resource_mut::<Saves>().set_folder(&folder);
        world.resource_mut::<Saves>().save("one");
        game.frame();
        // The save is from before the entity of the loop was there.
        let [_, _, loops] = game.app.world().resource::<Sounds>().0;
        let hum = game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
        let world = game.app.world();
        let id = world.resource_mut::<SaveIds>().assign();
        world.commands().insert(hum, id);
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience], "{which}");
        go(&game.app, GameState::Paused);
        assert_eq!(heard(&game.frames(10)), [], "{which}");
        go(&game.app, GameState::InGame);
        assert_silent(&mut game, which);
        assert_eq!(game.stats().active_voices, 0, "{which}");
        assert!(!game.app.world().is_alive(hum), "{which}");
    }
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_loop_that_a_change_of_mode_takes_away_as_a_pause_ends_is_not_heard() {
    // The pause menu's "Retreat": play goes on, in the other mode.
    for (end, has_it_go_on) in ENDS {
        let app = with_menu()
            .add_mode(Scene::Map)
            .on_exit_mode(Scene::Map, "clear", |world, _| clear_emitters(world));
        let mut game = paused_with_loop(app);
        game.app.world().resource_mut::<GoOn>().to = Some(Scene::Battle);
        has_it_go_on(&game.app);
        if end == "between two frames" {
            to_battle(&game.app);
        }
        assert_silent(&mut game, end);
        assert!(
            game.app
                .world()
                .resource::<Modes<Scene>>()
                .is(Scene::Battle)
        );
        assert_eq!(game.stats().active_voices, 0, "{end}");
    }
}

#[test]
fn a_transition_s_systems_play_as_the_state_it_leads_to_has_it() {
    fn paused(world: &World, _: &Transition) {
        play(world, Bus::Sfx, false);
        play(world, Bus::Ui, false);
    }
    fn in_play(world: &World, transition: &Transition) {
        if transition.from == Some(GameState::Paused) {
            play(world, Bus::Sfx, false);
        }
    }
    let app = in_game()
        .on_enter(StateKind::Paused, "paused", paused)
        .on_enter(StateKind::InGame, "in_play", in_play);
    let mut game = game(app);
    game.frame();
    go(&game.app, GameState::Paused);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui]);
    assert_eq!(game.stats().active_voices, 1);
    go(&game.app, GameState::InGame);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui, Bus::Sfx]);
}

#[test]
fn what_the_enter_systems_of_boot_play_as_a_pause_ends_is_heard() {
    fn enter(world: &World, _: &Transition) {
        play(world, Bus::Sfx, false);
    }
    let app = App::new(Config::default())
        .insert_resource(StateMachine::new(GameState::Paused))
        .on_enter(StateKind::Boot, "enter", enter);
    let mut game = game(app);
    game.frames(FADE);
    go(&game.app, GameState::Boot);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Sfx]);
}

#[test]
fn a_loop_that_a_change_of_mode_takes_as_a_system_lets_the_world_go_on_is_not_heard() {
    // The world goes on by the speed that the state's enter system gives it,
    // after the transition and before the change of mode.
    let app = in_game()
        .on_enter(StateKind::InGame, "go", |world, _| {
            world.resource_mut::<SimSpeed>().0 = 1.0;
        })
        .add_mode(Scene::Map)
        .on_exit_mode(Scene::Map, "clear", |world, _| clear_emitters(world));
    let mut game = paused_with_loop(app);
    set_speed(&game.app, 0.0);
    go(&game.app, GameState::InGame);
    to_battle(&game.app);
    assert_silent(&mut game, "a speed of 1 again");
    assert_eq!(game.app.world().resource::<SimSpeed>().0, 1.0);
    assert_eq!(game.stats().active_voices, 0);
}

/// Every entity that has an emitter.
fn emitters(world: &World) -> Vec<Entity> {
    world.read::<AudioEmitter>().entities().to_vec()
}

/// Takes the emitters out of the world.
fn clear_emitters(world: &World) {
    for entity in emitters(world) {
        world.commands().despawn(entity);
    }
}

/// Takes the emitters out of the world, as a game clears it.
fn clear(world: &World, _: &Transition) {
    clear_emitters(world);
}

/// A game in play, `app`'s, where an entity's ambience loops and an effect
/// has started, then paused for a while: both are held.
fn paused_with_sound(app: App) -> Game {
    let mut game = game(app);
    let [_, _, loops] = game.app.world().resource::<Sounds>().0;
    game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
    play(game.app.world(), Bus::Sfx, false);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Sfx, Bus::Ambience]);
    go(&game.app, GameState::Paused);
    assert_eq!(heard(&game.frames(10)), []);
    assert_eq!(game.stats().active_voices, 2);
    game
}

#[test]
fn what_was_held_of_a_world_left_for_the_main_menu_is_not_heard_again() {
    let app = in_game().on_enter(StateKind::MainMenu, "clear", clear);
    let mut game = paused_with_sound(app);
    // The button's click, which the menu's sound goes on with.
    play(game.app.world(), Bus::Ui, false);
    go(&game.app, GameState::MainMenu);
    let click = LEVELS[0].1 * FRAC_1_SQRT_2;
    for frame in 0..20 {
        let out = game.frame();
        assert_eq!(heard(&out), [Bus::Ui], "frame {frame}");
        let louder = out.iter().position(|&x| x > click + 1e-3);
        assert_eq!(louder, None, "frame {frame}");
    }
    assert_eq!(game.stats().active_voices, 1);
    // The buses are the menu's.
    play(game.app.world(), Bus::Sfx, false);
    assert_eq!(heard(&game.frame()), [Bus::Ui, Bus::Sfx]);
}

/// Checks that ten frames are silent: the loop of the tests is fifty times
/// as loud as what this lets through.
#[track_caller]
fn assert_silent(game: &mut Game, case: &str) {
    for frame in 0..10 {
        let out = game.frame();
        let loudest = out.iter().fold(0.0_f32, |most, x| most.max(x.abs()));
        assert!(loudest < 2e-3, "{case}, frame {frame}: {loudest}");
    }
}

#[test]
fn what_was_held_of_a_world_that_is_left_ends_though_the_queue_is_full() {
    let app = in_game().on_enter(StateKind::MainMenu, "clear", clear);
    let mut game = paused_with_sound(app);
    game.fill_queue();
    go(&game.app, GameState::MainMenu);
    assert_silent(&mut game, "the main menu");
    assert_eq!(game.stats().active_voices, 0);
    // The buses are the menu's from the frame that finds room in the queue.
    play(game.app.world(), Bus::Sfx, false);
    assert_eq!(heard(&game.frame()), [Bus::Sfx]);
}

/// Whether the pause menu has the game go on, from its next tick or frame,
/// and in which mode, if in another: a resource.
#[derive(Default)]
struct GoOn {
    tick: bool,
    frame: bool,
    to: Option<Scene>,
}

/// Has the game go on, if `asked`, in the mode `to`, if there is one.
fn go_on(world: &World, asked: &mut bool, to: Option<Scene>) {
    if std::mem::take(asked) {
        let mut state = world.resource_mut::<StateMachine>();
        state.set(GameState::InGame);
        if let Some(mode) = to {
            world.resource_mut::<Modes<Scene>>().set(mode);
        }
    }
}

/// An app in play whose pause menu has the game go on as [`GoOn`] says.
fn with_menu() -> App {
    in_game()
        .insert_resource(GoOn::default())
        .add_fixed_system_in(
            StateKind::Paused,
            FixedStage::Gameplay,
            "menu_tick",
            |world, _| {
                let asked = &mut *world.resource_mut::<GoOn>();
                go_on(world, &mut asked.tick, asked.to);
            },
        )
        .add_frame_system(FrameStage::Ui, "menu_frame", |world, _| {
            let asked = &mut *world.resource_mut::<GoOn>();
            go_on(world, &mut asked.frame, asked.to);
        })
}

/// Who may have the game go on from its pause.
const ENDS: [(&str, Change); 3] = [
    ("between two frames", |app| go(app, GameState::InGame)),
    ("a tick", |app| {
        app.world().resource_mut::<GoOn>().tick = true;
    }),
    ("a frame", |app| {
        app.world().resource_mut::<GoOn>().frame = true;
    }),
];

/// A game in play, `app`'s, where only an entity's ambience loops, then
/// paused for a while.
fn paused_with_loop(app: App) -> Game {
    let mut game = game(app);
    let [_, _, loops] = game.app.world().resource::<Sounds>().0;
    game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
    go(&game.app, GameState::Paused);
    assert_eq!(heard(&game.frames(10)), []);
    assert_eq!(game.stats().active_voices, 1);
    game
}

#[test]
fn a_loop_that_the_end_of_a_pause_takes_away_is_not_heard_again() {
    fn restart(world: &World, transition: &Transition) {
        if transition.from == Some(GameState::Paused) {
            clear(world, transition);
        }
    }
    let takes: [(&str, With); 2] = [
        ("as the pause is left", |app| {
            app.on_exit(StateKind::Paused, "clear", clear)
        }),
        ("as play goes on", |app| {
            app.on_enter(StateKind::InGame, "restart", restart)
        }),
    ];
    for (take, with) in takes {
        for (end, has_it_go_on) in ENDS {
            let mut game = paused_with_loop(with(with_menu()));
            has_it_go_on(&game.app);
            assert_silent(&mut game, &format!("{take}, {end}"));
            let world = game.app.world();
            assert!(world.resource::<StateMachine>().is(StateKind::InGame));
            assert_eq!(game.stats().active_voices, 0, "{take}, {end}");
        }
    }
}

#[test]
fn a_loop_on_a_bus_that_played_on_fades_out_as_the_end_of_a_pause_takes_it() {
    let mut game = game(in_game().on_exit(StateKind::Paused, "clear", clear));
    let [hums, _, loops] = game.app.world().resource::<Sounds>().0;
    let params = PlayParams {
        bus: Bus::Ui,
        looped: true,
        ..PlayParams::default()
    };
    game.spawn(Vec2::ZERO, AudioEmitter::new(hums, params));
    game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui, Bus::Ambience]);
    go(&game.app, GameState::Paused);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui]);
    go(&game.app, GameState::InGame);
    // Over 100 ms, six frames, as an emitter that stops does.
    let level = LEVELS[0].1 * FRAC_1_SQRT_2;
    for frame in 1..=6 {
        let out = game.frame();
        let left = level * (6 - frame) as f32 / 6.0;
        let last = out[out.len() - 2];
        assert!((last - left).abs() < 1e-3, "frame {frame}: {last}");
    }
    assert_eq!(heard(&game.frame()), []);
}

#[test]
fn a_loop_that_goes_while_its_bus_is_held_for_a_frame_fades_out() {
    let mut game = game(in_game());
    let [_, _, loops] = game.app.world().resource::<Sounds>().0;
    let hum = game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
    // A third of the way to silence.
    set_speed(&game.app, 0.0);
    game.frame();
    assert!(game.app.world_mut().despawn(hum));
    set_speed(&game.app, 1.0);
    // The bus rises by a third of what it had fallen, and the loop is a
    // sixth of the way out, as an emitter that stops while its bus plays.
    let out = game.frame();
    let level = LEVELS[2].1 * FRAC_1_SQRT_2;
    let left = level * (7.0 / 9.0) * (5.0 / 6.0);
    let last = out[out.len() - 2];
    assert!((last - left).abs() < 1e-3, "{last}");
    assert_eq!(heard(&game.frames(6)), []);
}

#[test]
fn a_loop_that_the_start_of_a_pause_takes_away_falls_silent_with_its_bus() {
    let mut game = game(in_game().on_enter(StateKind::Paused, "clear", clear));
    let [_, _, loops] = game.app.world().resource::<Sounds>().0;
    game.spawn(Vec2::ZERO, AudioEmitter::looped(loops));
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
    go(&game.app, GameState::Paused);
    // It is not cut off: over the first frame, of a third of the bus's fade
    // and a sixth of its own, it only grows quieter.
    let out = game.frame();
    let level = LEVELS[2].1 * FRAC_1_SQRT_2;
    let left = level * (2.0 / 3.0) * (5.0 / 6.0);
    let last = out[out.len() - 2];
    assert!((last - left).abs() < 1e-3, "{last}");
    // Its voice is let go in the frame after its bus falls silent.
    assert_eq!(heard(&game.frames(FADE)), []);
    assert_eq!(game.stats().active_voices, 0);
}

#[test]
fn an_emitter_that_lost_a_part_as_a_pause_ended_is_silent_until_it_is_whole() {
    /// Takes a component of the entity's, and gives back what puts it back.
    type Take = fn(&World, Entity) -> Box<dyn Fn(&World)>;
    let takes: [(&str, Take); 2] = [
        ("its `AudioEmitter`", |world, entity| {
            let emitter = world.write::<AudioEmitter>().remove(entity);
            let emitter = emitter.expect("it has one");
            Box::new(move |world| {
                world.write().insert(entity, emitter);
            })
        }),
        ("its `Transform`", |world, entity| {
            let transform = world.write::<Transform>().remove(entity);
            let transform = transform.expect("it has one");
            Box::new(move |world| {
                world.write().insert(entity, transform);
            })
        }),
    ];
    for (part, take) in takes {
        let mut game = paused_with_loop(in_game());
        let entity = emitters(game.app.world())[0];
        let put_back = take(game.app.world(), entity);
        go(&game.app, GameState::InGame);
        assert_silent(&mut game, part);
        put_back(game.app.world());
        assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience], "{part}");
        assert_eq!(game.stats().active_voices, 1, "{part}");
    }
}

#[test]
fn a_pause_that_ends_in_a_world_that_stands_still_lets_nothing_through() {
    /// Starts a fast-forward that lasts.
    fn start(world: &World) {
        let mut forward = world.resource_mut::<FastForward>();
        forward.start(u64::MAX, Duration::ZERO);
    }
    let stills: [(&str, With, Change); 3] = [
        ("a fast-forward waits", |app| app, |app| start(app.world())),
        (
            "play starts one",
            |app| {
                app.on_enter(StateKind::InGame, "start", |world, transition| {
                    if transition.from == Some(GameState::Paused) {
                        start(world);
                    }
                })
            },
            |_| {},
        ),
        (
            "play goes on at a speed of 0",
            |app| {
                app.on_enter(StateKind::InGame, "stop", |world, transition| {
                    if transition.from == Some(GameState::Paused) {
                        world.resource_mut::<SimSpeed>().0 = 0.0;
                    }
                })
            },
            |_| {},
        ),
    ];
    for (still, with, before) in stills {
        for (end, has_it_go_on) in ENDS {
            let mut game = paused_with_loop(with(with_menu()));
            before(&game.app);
            has_it_go_on(&game.app);
            let case = format!("{still}, {end}");
            assert_silent(&mut game, &case);
            // It waits all along, and goes on with the world.
            assert_eq!(game.stats().active_voices, 1, "{case}");
            game.app.world().resource_mut::<FastForward>().stop();
            set_speed(&game.app, 1.0);
            assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience], "{case}");
        }
    }
}

/// Whether the next tick leaves for the main menu, as at a click on a pause
/// menu's button: a resource.
struct Quit(bool);

fn quit(world: &World, _: &Tick) {
    if world.resource::<Quit>().0 {
        let mut state = world.resource_mut::<StateMachine>();
        state.set(GameState::MainMenu);
    }
}

#[test]
fn the_main_menu_s_frame_systems_are_heard_from_its_first_frame() {
    fn chirp(world: &World, _: &Frame) {
        if world.resource::<StateMachine>().is(StateKind::MainMenu) {
            play(world, Bus::Sfx, false);
        }
    }
    // A tick asks for the menu, or something between two frames.
    let asks: [(&str, Change); 2] = [
        ("a tick", |app| app.world().resource_mut::<Quit>().0 = true),
        ("a frame", |app| go(app, GameState::MainMenu)),
    ];
    for (who, ask) in asks {
        let app = in_game()
            .insert_resource(Quit(false))
            .add_fixed_system_in(StateKind::Paused, FixedStage::Gameplay, "quit", quit)
            .on_enter(StateKind::MainMenu, "clear", clear)
            .add_frame_system(FrameStage::Ui, "chirp", chirp);
        let mut game = paused_with_sound(app);
        ask(&game.app);
        // One a frame, and none of those that were held.
        for frames in 1..=3 {
            game.frame();
            assert_eq!(game.stats().active_voices, frames, "{who}");
        }
    }
}

#[test]
fn a_loop_that_the_main_menu_keeps_goes_on_there() {
    let mut game = paused_with_sound(in_game());
    go(&game.app, GameState::MainMenu);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
}

#[test]
fn a_level_restarted_from_a_pause_sounds_as_one_that_starts() {
    /// The level's own sounds: a loop, and an effect of an entity, which is
    /// heard only if its bus plays as it starts.
    fn fill(world: &World, transition: &Transition) {
        if matches!(transition.from, Some(GameState::Loading(_))) {
            let [_, effect, loops] = world.resource::<Sounds>().0;
            let effect = AudioEmitter::new(effect, PlayParams::default());
            for emitter in [AudioEmitter::looped(loops), effect] {
                let entity = world.commands().spawn();
                entity.with(Transform::default()).with(emitter);
            }
        }
    }
    let meadow = || GameState::Loading(LevelId::new("meadow"));
    let mut game = game(
        App::new(Config::default())
            .collision_layers(&["World"])
            .insert_resource(StateMachine::new(meadow()))
            .on_enter(StateKind::Loading, "clear", clear)
            .on_enter(StateKind::InGame, "fill", fill),
    );
    for (path, bytes) in level_files() {
        game.files.insert(&path, bytes);
    }
    let in_play = |game: &Game| {
        let world = game.app.world();
        world.resource::<StateMachine>().is(StateKind::InGame)
    };
    // The frames from the one that brings the level into play, in which its
    // sounds start, less those in which a bus that was held rises.
    let started = |game: &mut Game| {
        let mut out = game.frame();
        while !in_play(game) {
            assert_eq!(heard(&out), []);
            out = game.frame();
        }
        let mut frames = vec![out];
        for _ in 0..80 {
            frames.push(game.frame());
        }
        frames.split_off(FADE)
    };
    let first = started(&mut game);
    assert_eq!(heard(&first[0]), [Bus::Sfx, Bus::Ambience]);
    assert_eq!(heard(&first[70]), [Bus::Ambience], "the effect is over");
    // An effect of the old level's, held for good.
    play(game.app.world(), Bus::Sfx, false);
    game.frames(5);
    go(&game.app, GameState::Paused);
    assert_eq!(heard(&game.frames(10)), []);
    go(&game.app, meadow());
    assert_eq!(heard(&game.frame()), [], "on the loading screen");
    assert!(!in_play(&game));
    let again = started(&mut game);
    assert_eq!(heard(&again[0]), [Bus::Sfx, Bus::Ambience]);
    assert!(again == first, "sample for sample");
}

nadir_scene::reflect_newtype! {
    /// A resource that another game's saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Gold(i32);
}

/// How each load of a game ended.
#[derive(Default)]
struct Loads(Vec<&'static str>);

fn note_loads(world: &World, _: &Tick) {
    let events = world.resource::<Events<SaveEvent>>();
    let ends = events.tick_events().iter().filter_map(|event| match event {
        SaveEvent::Loaded { .. } => Some("loaded"),
        SaveEvent::LoadFailed { missing: true, .. } => Some("no such slot"),
        SaveEvent::LoadFailed { missing: false, .. } => Some("not restored"),
        _ => None,
    });
    world.resource_mut::<Loads>().0.extend(ends);
}

#[test]
fn a_save_loaded_from_a_pause_ends_the_effects_held_and_one_that_fails_ends_none() {
    let folder = std::env::temp_dir().join(format!("nadir-held-sound-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let saves = |app: &App, change: fn(&mut Saves)| change(&mut app.world().resource_mut());
    // A save that names a resource which the game below has not.
    let mut other = in_game()
        .register_saved_resource::<Gold>()
        .insert_resource(Gold(0));
    other.world().resource_mut::<Saves>().set_folder(&folder);
    saves(&other, |saves| saves.save("other"));
    for _ in 0..2 {
        other.update(TICK, &[]);
    }
    let app = in_game()
        .insert_resource(Loads::default())
        .add_fixed_system(FixedStage::Gameplay, "note_loads", note_loads);
    let mut game = paused_with_sound(app);
    game.app.world().resource_mut::<Saves>().set_folder(&folder);
    saves(&game.app, |saves| saves.load("none"));
    game.frames(3);
    assert_eq!(game.stats().active_voices, 2, "there is no such slot");
    saves(&game.app, |saves| saves.load("other"));
    game.frames(3);
    assert_eq!(game.stats().active_voices, 2, "the world is as it was");
    saves(&game.app, |saves| saves.save("one"));
    game.frames(3);
    assert_eq!(game.stats().active_voices, 2);
    saves(&game.app, |saves| saves.load("one"));
    game.frames(3);
    // The loop is the entity's, which no save holds.
    assert_eq!(game.stats().active_voices, 1);
    let loads = std::mem::take(&mut game.app.world().resource_mut::<Loads>().0);
    assert_eq!(loads, ["no such slot", "not restored", "loaded"]);
    go(&game.app, GameState::InGame);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ambience]);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_game_chooses_the_buses_and_may_change_them_while_they_are_held() {
    let app = in_game().insert_resource(PausedBuses {
        music: true,
        ambience: false,
        ..PausedBuses::default()
    });
    let mut game = band(app);
    let change = |game: &Game, buses| *game.app.world().resource_mut::<PausedBuses>() = buses;
    set_speed(&game.app, 0.0);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui, Bus::Ambience]);
    change(
        &game,
        PausedBuses {
            ui: true,
            music: true,
            ..PausedBuses::NONE
        },
    );
    assert_eq!(heard(&game.frames(FADE)), [Bus::Sfx, Bus::Ambience]);
    change(&game, PausedBuses::NONE);
    assert_eq!(heard(&game.frames(FADE)), ALL);
    // One taken out as the world goes on is let go of all the same.
    change(&game, PausedBuses::default());
    assert_eq!(heard(&game.frames(FADE)), FREE);
    change(&game, PausedBuses::NONE);
    set_speed(&game.app, 1.0);
    assert_eq!(heard(&game.frames(FADE)), ALL);
}

#[test]
fn a_bus_the_game_pauses_itself_is_left_alone() {
    let mut game = band(in_game());
    let audio = |game: &Game, change: fn(&Audio)| change(&game.app.world().resource());
    // A dialog quiets the music.
    audio(&game, |audio| audio.pause_bus(Bus::Music, 0));
    set_speed(&game.app, 0.0);
    assert_eq!(heard(&game.frames(FADE)), [Bus::Ui]);
    set_speed(&game.app, 1.0);
    assert_eq!(
        heard(&game.frames(FADE)),
        [Bus::Ui, Bus::Sfx, Bus::Ambience]
    );
}

#[test]
fn a_change_that_the_full_queue_dropped_is_sent_again() {
    let mut game = band(in_game());
    game.fill_queue();
    set_speed(&game.app, 0.0);
    // The mixer empties the queue after the frame that filled it.
    assert_eq!(heard(&game.frame()), ALL);
    assert_eq!(heard(&game.frames(FADE)), FREE);
    game.fill_queue();
    set_speed(&game.app, 1.0);
    assert_eq!(heard(&game.frame()), FREE);
    assert_eq!(heard(&game.frames(FADE)), ALL);
}

#[test]
fn a_frame_in_which_nothing_changes_sends_nothing() {
    for (cause, stop, _) in CAUSES {
        // The mixer never renders: the queue, of 1,024 commands, only fills.
        let mut game = game(in_game());
        stop(&game.app);
        for _ in 0..1_500 {
            game.app.update(TICK, &[]);
        }
        assert_eq!(game.stats().dropped, 0, "{cause}");
    }
}

/// Runs a frame in which `key` is pressed and let go, and gives back its
/// sound.
#[cfg(feature = "dev")]
fn press(game: &mut Game, key: nadir_core::Key) -> Vec<f32> {
    let events = [true, false].map(|pressed| nadir_platform::Event::Key {
        key,
        pressed,
        repeat: false,
    });
    game.app.update(TICK, &events);
    let mut out = vec![0.0; crate::sound::tests::FRAME * 2];
    game.mixer.render(&mut out, 2, RATE);
    out
}

#[cfg(feature = "dev")]
#[test]
fn f5_holds_the_sound_across_a_world_that_is_left() {
    use nadir_core::Key;

    let app = in_game().insert_resource(Quit(false)).add_fixed_system_in(
        StateKind::InGame,
        FixedStage::Gameplay,
        "quit",
        quit,
    );
    let mut game = band(app);
    press(&mut game, Key::F5);
    assert_eq!(heard(&game.frames(FADE - 1)), FREE);
    game.app.world().resource_mut::<Quit>().0 = true;
    // F6 runs the tick that leaves.
    assert_eq!(heard(&press(&mut game, Key::F6)), FREE);
    let world = game.app.world();
    assert!(world.resource::<StateMachine>().is(StateKind::MainMenu));
    for frame in 0..10 {
        assert_eq!(heard(&game.frame()), FREE, "frame {frame}");
    }
}

#[cfg(feature = "dev")]
#[test]
fn f5_holds_the_sound_in_a_menu_too_and_f6_steps_in_silence() {
    use nadir_core::Key;

    fn shoot(world: &World, _: &Tick) {
        if world.resource::<HeldSound>().time_paused {
            play(world, Bus::Sfx, false);
        }
    }
    for state in [GameState::InGame, GameState::MainMenu] {
        let app = App::new(Config::default())
            .insert_resource(StateMachine::new(state.clone()))
            .add_fixed_system_in(state.kind(), FixedStage::Gameplay, "shoot", shoot);
        let mut game = band(app);
        press(&mut game, Key::F5);
        assert_eq!(heard(&game.frames(FADE - 1)), FREE, "{state}");
        for _ in 0..5 {
            press(&mut game, Key::F6);
        }
        assert_eq!(heard(&game.frames(10)), FREE, "{state}");
        press(&mut game, Key::F5);
        assert_eq!(heard(&game.frames(FADE - 1)), ALL, "{state}");
    }
}
