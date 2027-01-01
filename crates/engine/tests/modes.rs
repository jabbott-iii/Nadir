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

//! A replay across changes of mode (roadmap M18.3, `docs/subsystems/scene.md`,
//! "Modes"): a small campaign, built from `nadir`'s public API, is played live
//! and recorded, and its replay must meet the same modes at the same ticks,
//! with the same world in each, whatever the frames.
//!
//! The campaign: a fleet flies over a map until its player engages, which
//! asks for a battle, through a briefing that is skipped at once. A battle
//! begins paused, for the player's orders, and one that is won leads over the
//! map into the dock. Before a battle that will be lost, the game is saved: in
//! the tick that engages, or by the briefing. The loss loads that save, whose
//! change of mode is still to be made: in the battle's last tick, or through a
//! mode of its own, the defeat. One stay in the dock ends in a battle on a
//! level of its own, which the game loads along with the mode, so a save made
//! after it is loaded through that level. The player pauses now and then.
//!
//! Most of these changes ask for the next one in their enter systems: a mode,
//! the pause, a save or a load. If one waited for the next tick or the end of
//! the frame, whichever comes first, a tick would run in between at some
//! pacings and not at others, and the replay would leave the game it was
//! recorded from.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{env, fs, process};

use nadir::assets::{AssetError, AssetPath, OnFailure, Source};
use nadir::ecs::{Component, Events, FixedStage, World};
use nadir::input::{
    ActionKind, ActionMap, ActionSet, ActionState, Binding, InputPlayer, InputRecorder,
};
use nadir::prelude::*;
use nadir::scene::ReflectEnum;
use nadir::{Event, Replay, SaveEvent, SaveIds};
use nadir_codec::{Limits, json, kbj};

/// The seed of the game's random numbers.
const SEED: u64 = 18_301;

/// How many ticks the live run runs, at least: twenty seconds.
const TICKS: usize = 1_200;

/// One tick's length, as a frame.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The live run's frames, round and round: of no tick, of one, of several.
const LIVE: [Duration; 8] = [
    TICK,
    Duration::from_nanos(8_333_333),
    Duration::from_nanos(41_666_667),
    Duration::ZERO,
    Duration::from_nanos(50_000_000),
    TICK,
    Duration::from_nanos(5_555_555),
    Duration::from_nanos(33_333_334),
];

/// Other pacings for its replay: one tick a frame, a mix unlike the live
/// run's, and frames of seven ticks.
const PACINGS: [&[Duration]; 3] = [
    &[TICK],
    &[
        Duration::from_nanos(25_000_000),
        Duration::ZERO,
        Duration::from_nanos(4_166_667),
        Duration::from_nanos(66_666_667),
        Duration::from_nanos(8_333_333),
        TICK,
    ],
    &[Duration::from_nanos(116_666_669)],
];

/// How many ticks a battle lasts, and a stay in the dock.
const BATTLE: u32 = 40;
const STAY: u32 = 10;

/// The battles that are lost, by their number from the program's start: two
/// before the game has loaded its level, and two after. Of each two, the first
/// is saved and loaded by ticks.
const LOST: [u32; 4] = [2, 3, 6, 7];

/// Those that the briefing saves, and that the defeat loads.
const LOST_BY_MODES: [u32; 2] = [3, 7];

// -- the game ------------------------------------------------------------------

nadir::scene::reflect_enum! {
    /// What the player does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Briefing, Battle, Defeat, Dock }
}

impl Mode for Scene {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Move,
    Engage,
    Pause,
}

impl ActionSet for Act {
    const ALL: &'static [Self] = &[Act::Move, Act::Engage, Act::Pause];

    fn index(self) -> usize {
        self as usize
    }

    fn name(self) -> &'static str {
        match self {
            Act::Move => "move",
            Act::Engage => "engage",
            Act::Pause => "pause",
        }
    }

    fn kind(self) -> ActionKind {
        match self {
            Act::Move => ActionKind::Axis2,
            Act::Engage | Act::Pause => ActionKind::Button,
        }
    }
}

nadir::scene::reflect_newtype! {
    /// A ship of a battle, by its number.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Ship(u32);
}

impl Component for Ship {}

nadir::scene::reflect_struct! {
    /// How the campaign goes, which saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Campaign {
        /// The battles won.
        won: u32,
        /// The ticks left of the battle, or of the stay in the dock.
        left: u32,
    }
}

/// The game's random numbers, which no save keeps.
struct Dice(Pcg32);

/// The battles begun since the program started, those of a game that was
/// loaded over included.
struct Begun(u32);

/// The replay of the run, tick after tick.
struct Recorder(InputRecorder<Act>);

/// What happened, in order: each tick with the state, the mode and the hash
/// of the world it starts from, and each enter or exit system.
#[derive(Default)]
struct Log(Vec<String>);

fn note(world: &World, line: String) {
    world.resource_mut::<Log>().0.push(line);
}

fn note_tick(world: &World, tick: &Tick) {
    let state = world.resource::<StateMachine>().state().to_string();
    let mode = world.resource::<Modes<Scene>>().mode();
    let hash = nadir::world_hash(world);
    let index = tick.index;
    note(
        world,
        format!("tick {index}: {state}, {mode:?}, {hash:016x}"),
    );
}

fn record(world: &World, _: &Tick) {
    let state = world.resource::<ActionState<Act>>();
    world.resource_mut::<Recorder>().0.record(&state);
}

/// Every save and load of the run goes well.
fn hear(world: &World, _: &Tick) {
    for event in world.resource::<Events<SaveEvent>>().tick_events() {
        match event {
            SaveEvent::Saved { .. } | SaveEvent::Loaded { .. } => {}
            failed => panic!("{failed:?}"),
        }
    }
}

fn ask(world: &World, mode: Scene) {
    world.resource_mut::<Modes<Scene>>().set(mode);
}

/// Saves the game before the battle that comes, if it will be lost and it is
/// for a mode's system to do so, or, if not, for a tick's.
fn save_before_loss(world: &World, by_a_mode: bool) {
    let next = world.resource::<Begun>().0 + 1;
    if LOST.contains(&next) && LOST_BY_MODES.contains(&next) == by_a_mode {
        world.resource_mut::<Saves>().save("auto");
    }
}

/// Pauses the game, or has it go on.
fn pause(world: &World, _: &Tick) {
    if world
        .resource::<ActionState<Act>>()
        .just_pressed(Act::Pause)
    {
        let mut states = world.resource_mut::<StateMachine>();
        let next = if states.is(StateKind::Paused) {
            GameState::InGame
        } else {
            GameState::Paused
        };
        states.set(next);
    }
}

/// On the map: steers the fleet, and engages.
fn fly(world: &World, _: &Tick) {
    let actions = world.resource::<ActionState<Act>>();
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    for (fleet, _) in players.iter() {
        // A fleet that a save brought has none.
        velocities.insert(fleet, Velocity(actions.axis2(Act::Move) * 90.0));
    }
    if actions.just_pressed(Act::Engage) {
        // Made after the tick and before the change, which it keeps.
        save_before_loss(world, false);
        ask(world, Scene::Briefing);
    }
}

/// In a battle: the ships swerve, and the battle ends.
fn fight(world: &World, _: &Tick) {
    let mut dice = world.resource_mut::<Dice>();
    let ships = world.read::<Ship>();
    let mut velocities = world.write::<Velocity>();
    for (ship, _) in ships.iter() {
        velocities.insert(ship, heading(&mut dice.0));
    }
    let mut campaign = world.resource_mut::<Campaign>();
    campaign.left -= 1;
    if campaign.left > 0 {
        return;
    }
    let battle = world.resource::<Begun>().0;
    if LOST_BY_MODES.contains(&battle) {
        ask(world, Scene::Defeat);
    } else if LOST.contains(&battle) {
        world.resource_mut::<Saves>().load("auto");
    } else {
        campaign.won += 1;
        ask(world, Scene::Map);
    }
}

/// In the dock: the fleet waits, then goes back to the map, or, once, to a
/// battle over the pond.
fn refuel(world: &World, _: &Tick) {
    let mut campaign = world.resource_mut::<Campaign>();
    campaign.left -= 1;
    if campaign.left > 0 {
        return;
    }
    if campaign.won == 2 {
        let mut states = world.resource_mut::<StateMachine>();
        states.set(GameState::Loading("pond".into()));
        ask(world, Scene::Battle);
    } else {
        ask(world, Scene::Map);
    }
}

fn heading(dice: &mut Pcg32) -> Velocity {
    Velocity(Vec2::new(dice.range(-60.0..60.0), dice.range(-60.0..60.0)))
}

/// As a battle begins: its ships, which wait for the player's orders. No save
/// was made in one, so none brings them.
fn open_battle(world: &World, change: &ModeChange<Scene>) {
    assert!(!change.restored);
    world.resource_mut::<StateMachine>().set(GameState::Paused);
    world.resource_mut::<Begun>().0 += 1;
    world.resource_mut::<Campaign>().left = BATTLE;
    let mut dice = world.resource_mut::<Dice>();
    let mut ids = world.resource_mut::<SaveIds>();
    for number in 0..12 {
        let at = Vec2::new(dice.0.range(0.0..300.0), dice.0.range(0.0..200.0));
        world
            .commands()
            .spawn()
            .with(ids.assign())
            .with(Ship(number))
            .with(Transform::at(at));
    }
}

fn close_battle(world: &World, _: &ModeChange<Scene>) {
    for &ship in world.read::<Ship>().entities() {
        world.commands().despawn(ship);
    }
}

/// The level that the game loads: of nothing but its size and background.
struct Assets;

impl Source for Assets {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        if path.as_str() != "levels/pond.klvl" {
            return Err(AssetError::NotFound);
        }
        let text = r#"{ "version": 2, "size": [16, 16], "background": [1, 2, 3], "assets": [],
                        "tilesets": [], "layers": [], "tall": [], "entities": [] }"#;
        let value = json::parse(text, Limits::default()).expect("the test's JSON");
        Ok(kbj::encode(&value, Limits::default()).expect("encodable"))
    }
}

/// The game, about to begin, whose saves go to `folder`. With `workers`, it
/// has that many, and the parallel schedule.
fn game(folder: &PathBuf, workers: Option<usize>) -> App {
    let mut map = ActionMap::<Act>::new().expect("a valid set");
    let wasd = Binding::KeyComposite2 {
        up: Key::W,
        down: Key::S,
        left: Key::A,
        right: Key::D,
    };
    map.bind(Act::Move, 0, wasd).expect("fits");
    for (act, key) in [(Act::Engage, Key::Enter), (Act::Pause, Key::Escape)] {
        map.bind(act, 0, Binding::Key(key)).expect("fits");
    }
    let config = match workers {
        None => Config::default(),
        Some(workers) => Config {
            threads: Workers::Count(workers),
            schedule: ScheduleMode::Parallel,
            ..Config::default()
        },
    };
    let mut app = App::new(config)
        .insert_resource(AssetServer::with_source(Assets, OnFailure::Nothing))
        .insert_resource(StateMachine::new(GameState::InGame))
        .insert_resource(Recorder(InputRecorder::new().expect("a valid set")))
        .insert_resource(Dice(Pcg32::new(SEED, 1)))
        .insert_resource(Begun(0))
        .insert_resource(Log::default())
        .insert_resource(Campaign::default())
        .add_actions(map)
        .add_mode(Scene::Map)
        .register_saved_component::<Ship>()
        .register_saved_resource::<Campaign>()
        .add_fixed_system(FixedStage::Input, "note_tick", note_tick)
        .add_fixed_system(FixedStage::Input, "record", record)
        .add_fixed_system(FixedStage::Input, "hear", hear)
        .add_fixed_system(FixedStage::Input, "pause", pause)
        .add_fixed_system_in_mode_with(
            Scene::Map,
            FixedStage::Gameplay,
            "fly",
            fly,
            Access::new()
                .reads_resource::<ActionState<Act>>()
                .reads::<Player>()
                .writes::<Velocity>()
                .reads_resource::<Begun>()
                .writes_resource::<Saves>()
                .writes_resource::<Modes<Scene>>(),
        )
        .add_fixed_system_in_mode_with(
            Scene::Battle,
            FixedStage::Gameplay,
            "fight",
            fight,
            Access::new()
                .reads::<Ship>()
                .writes::<Velocity>()
                .reads_resource::<Begun>()
                .writes_resource::<Dice>()
                .writes_resource::<Campaign>()
                .writes_resource::<Saves>()
                .writes_resource::<Modes<Scene>>(),
        )
        .add_fixed_system_in_mode_with(
            Scene::Dock,
            FixedStage::Gameplay,
            "refuel",
            refuel,
            Access::new()
                .writes_resource::<Campaign>()
                .writes_resource::<StateMachine>()
                .writes_resource::<Modes<Scene>>(),
        );
    for state in [StateKind::InGame, StateKind::Paused, StateKind::Loading] {
        app = app.on_enter(state, "note_state", |world, transition| {
            note(world, format!("{transition:?}"));
        });
    }
    for &mode in Scene::ALL {
        app = app
            .on_exit_mode(mode, "note_exit", |world, change| {
                note(world, format!("exit, {change:?}"));
            })
            .on_enter_mode(mode, "note_enter", |world, change| {
                note(world, format!("enter, {change:?}"));
            });
    }
    let mut app = app
        // The player skips it, and the save keeps that.
        .on_enter_mode(Scene::Briefing, "brief", |world, _| {
            save_before_loss(world, true);
            ask(world, Scene::Battle);
        })
        .on_enter_mode(Scene::Defeat, "try_again", |world, _| {
            world.resource_mut::<Saves>().load("auto");
        })
        .on_enter_mode(Scene::Battle, "open_battle", open_battle)
        .on_exit_mode(Scene::Battle, "close_battle", close_battle)
        .on_enter_mode(Scene::Map, "come_home", |world, change| {
            if change.from == Some(Scene::Battle) {
                ask(world, Scene::Dock);
            }
        })
        .on_enter_mode(Scene::Dock, "moor", |world, _| {
            world.resource_mut::<Campaign>().left = STAY;
        });
    app.world().resource_mut::<Saves>().set_folder(folder);
    let id = app.world().resource_mut::<SaveIds>().assign();
    app.world_mut()
        .spawn()
        .with(id)
        .with(Player)
        .with(Transform::at(Vec2::new(50.0, 50.0)));
    app
}

// -- runs ----------------------------------------------------------------------

/// What a run gave.
struct Run {
    replay: Vec<u8>,
    log: Vec<String>,
    /// How many of its frames had a tick after a change of mode, and how many
    /// a change of mode after their last tick.
    changed: (u32, u32),
}

fn is_tick(line: &str) -> bool {
    line.starts_with("tick ")
}

/// The ticks that `app` has run.
fn ticks(app: &App) -> usize {
    let log = app.world().resource::<Log>();
    log.0.iter().filter(|line| is_tick(line)).count()
}

/// Plays a game to its end: `frame` runs a frame of it, of the number it is
/// given, and returns whether the game goes on.
fn run(workers: Option<usize>, mut frame: impl FnMut(&mut App, usize) -> bool) -> Run {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let folder = env::temp_dir().join(format!("nadir-mode-replays-{}-{run}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    let mut app = game(&folder, workers);
    let mut changed = (0, 0);
    for number in 0..100_000 {
        let before = app.world().resource::<Log>().0.len();
        let goes_on = frame(&mut app, number);
        let log = app.world().resource::<Log>();
        let frame = &log.0[before..];
        let first_change = frame.iter().position(|line| line.starts_with("enter"));
        let last_tick = frame.iter().rposition(|line| is_tick(line));
        if let (Some(change), Some(tick)) = (first_change, last_tick) {
            if change < tick {
                changed.0 += 1;
            } else {
                changed.1 += 1;
            }
        }
        if !goes_on {
            break;
        }
    }
    let _ = fs::remove_dir_all(&folder);
    Run {
        replay: app.world().resource::<Recorder>().0.bytes().to_vec(),
        log: std::mem::take(&mut app.world().resource_mut::<Log>().0),
        changed,
    }
}

/// The campaign, live: the player steers, engages whenever the fleet is on
/// the map for a while, pauses now and then, and has every pause end after a
/// few frames, a battle's first one too.
fn live() -> Run {
    let mut paused = 0;
    run(None, |app, frame| {
        let key = |key, pressed| Event::Key {
            key,
            pressed,
            repeat: false,
        };
        let mut events = Vec::new();
        match frame % 90 {
            0 => events.push(key(Key::D, true)),
            30 => events.extend([key(Key::D, false), key(Key::S, true)]),
            60 => events.push(key(Key::S, false)),
            _ => {}
        }
        if frame % 23 == 20 {
            events.extend([key(Key::Enter, true), key(Key::Enter, false)]);
        }
        let states = app.world().resource::<StateMachine>();
        paused = if states.is(StateKind::Paused) {
            paused + 1
        } else {
            0
        };
        drop(states);
        if paused == 5 || (paused == 0 && frame % 61 == 40) {
            events.extend([key(Key::Escape, true), key(Key::Escape, false)]);
        }
        app.update(LIVE[frame % LIVE.len()], &events);
        ticks(app) < TICKS
    })
}

/// The campaign, as `replay` plays it, until the replay ends: `frame` runs a
/// frame of it.
fn replayed(replay: &[u8], workers: Option<usize>, frame: impl Fn(&mut App, usize)) -> Run {
    let bytes: &'static [u8] = Box::leak(replay.to_vec().into_boxed_slice());
    run(workers, |app, number| {
        if number == 0 {
            let player = InputPlayer::<Act>::new(bytes).expect("a replay of the test's actions");
            let game = std::mem::replace(app, App::new(Config::default()));
            *app = game.play_replay(player);
        }
        frame(app, number);
        matches!(*app.world().resource::<Replay>(), Replay::Playing { .. })
    })
}

/// The lines of `log` up to those of its tick `ticks`, one past the last that
/// was recorded, if it ran that far.
fn of_ticks(log: &[String], ticks: usize) -> &[String] {
    let after = log
        .iter()
        .enumerate()
        .filter(|(_, line)| is_tick(line))
        .nth(ticks);
    after.map_or(log, |(at, _)| &log[..at])
}

/// Checks that `found`, a run of a replay of `recorded`, went as it did.
#[track_caller]
fn assert_same(found: &Run, recorded: &Run, what: &str) {
    let ticks = recorded.log.iter().filter(|line| is_tick(line)).count();
    // What comes after the last tick may come in the frame after.
    let last = recorded.log.iter().rposition(|line| is_tick(line));
    let last = last.expect("ticks") + 1;
    let found = of_ticks(&found.log, ticks);
    assert!(found.len() >= last, "{what}: {} lines", found.len());
    for (line, (found, recorded)) in found.iter().zip(&recorded.log[..last]).enumerate() {
        assert_eq!(found, recorded, "{what}, line {line}");
    }
}

#[test]
fn a_replay_meets_the_same_modes_at_the_same_ticks_whatever_the_frames() {
    let recorded = live();
    let count = |part: &str| {
        recorded
            .log
            .iter()
            .filter(|line| line.contains(part))
            .count()
    };

    // The run went where it should.
    assert!(
        count("enter, ModeChange { from: Some(Briefing), to: Some(Battle)") > 7,
        "battles"
    );
    for skipped in [Scene::Briefing, Scene::Defeat] {
        let ticks = count(&format!(", {skipped:?}, "));
        assert_eq!(ticks, 0, "no tick runs in {skipped:?}");
    }
    assert_eq!(
        count("restored: true"),
        LOST.len(),
        "each lost battle loads its save"
    );
    assert_eq!(count("to: Loading"), 3, "a battle's level, and two saves'");
    assert!(count(": Paused, Map, ") > 0);
    let began = |line: &String| line.starts_with("enter") && line.contains("to: Some(Battle)");
    let mut lines = recorded.log.iter();
    while lines.any(began) {
        if let Some(tick) = lines.find(|line| is_tick(line)) {
            assert!(tick.contains(": Paused, Battle, "), "{tick}");
        }
    }
    let (among_ticks, after_ticks) = recorded.changed;
    assert!(
        among_ticks > 0 && after_ticks > 0,
        "modes change within a frame and at its end: {:?}",
        recorded.changed
    );

    let replay = &recorded.replay;
    for (number, pacing) in PACINGS.iter().enumerate() {
        for workers in [None, Some(1), Some(4)] {
            let run = replayed(replay, workers, |app, frame| {
                app.update(pacing[frame % pacing.len()], &[]);
            });
            assert_same(&run, &recorded, &format!("pacing {number}, {workers:?}"));
        }
    }
    // In fast-forwards: a change of mode ends one, and the next goes on.
    for budget in [Duration::ZERO, Duration::from_millis(1), Duration::MAX] {
        let run = replayed(replay, None, |app, _| {
            if !app.world().resource::<FastForward>().is_running() {
                let left = TICKS as u64 * 2;
                app.fast_forward(left, budget);
            }
            app.update(TICK, &[]);
        });
        assert_same(&run, &recorded, &format!("fast-forwards on {budget:?}"));
    }
}
