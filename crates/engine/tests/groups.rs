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

//! Groups of entities (roadmap M18.4, `docs/subsystems/ecs.md`, "Groups"),
//! built from `nadir`'s public API.
//!
//! A campaign: a fleet flies over its map, the main group, to a planet, where
//! a battle begins in a group of its own. The map is put to sleep, an arena is
//! loaded beside it, and the game saves itself. That battle is lost, so the
//! save is loaded, and it is fought again. It is won, its group is unloaded,
//! and the map goes on from where it was. All of it must go the same way
//! whatever the frames are, and under both schedules.
//!
//! And a crowd: ships of three groups that steer, touch, look for ways, and
//! have timers and stats, while their groups are stopped and started by turns.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{env, fs, process, thread};

use nadir::assets::{AssetError, AssetPath, OnFailure, Source};
use nadir::collision::seek;
use nadir::ecs::{Component, Events, FixedStage, World};
use nadir::prelude::*;
use nadir::stats::{Caps, Modifier, Op, SourceId, StatDefs, StatId};
use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
use nadir_codec::{Limits, json, kbj};

/// One tick's length, as a frame.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The group of the battle, beside the map's, the main one.
const BATTLE: Group = Group(1);

/// The schedules to compare: the serial one, and the parallel one with one
/// worker and with four.
const SCHEDULES: [(usize, ScheduleMode); 3] = [
    (0, ScheduleMode::Serial),
    (1, ScheduleMode::Parallel),
    (4, ScheduleMode::Parallel),
];

fn config((workers, schedule): (usize, ScheduleMode)) -> Config {
    Config {
        threads: Workers::Count(workers),
        schedule,
        ..Config::default()
    }
}

// -- the campaign ------------------------------------------------------------------

/// How many ticks a battle lasts.
const BATTLE_TICKS: u32 = 40;

/// The colors of the two levels' backgrounds, which are the frames' clear
/// color while they are drawn.
const SPACE: Color = Color::rgb(0, 0, 40);
const ARENA: Color = Color::rgb(60, 0, 0);

/// The map's planet, trader and fleet, and the arena's three raiders and its
/// mine, by the ids that their files give them.
const FIRST_ID: u64 = 1 << 62;
const PLANET: u64 = FIRST_ID + 1;
const TRADER: u64 = FIRST_ID + 2;
const FLEET: u64 = FIRST_ID + 3;
const RAIDERS: [u64; 3] = [FIRST_ID + 11, FIRST_ID + 12, FIRST_ID + 13];
const MINE: u64 = FIRST_ID + 14;

/// The map: the player's fleet, a planet in its way, whose zone is 20 pixels
/// across, and a trader that flies toward the planet from the other side.
const CAMPAIGN_FILE: &str = r#"{ "version": 2, "size": [400, 200], "background": [0, 0, 40],
    "assets": [], "tilesets": [], "layers": [], "tall": [],
    "grid": { "size": [4, 2], "cell": 100, "origin": [0, 0], "layer": "World",
              "solid": [0, 0, 0, 1, 0, 0, 0, 0] },
    "entities": [
      { "id": 4611686018427387905, "prefab": "planet", "position": [60, 50], "overrides": {} },
      { "id": 4611686018427387906, "prefab": "trader", "position": [100, 50], "overrides": {} },
      { "id": 4611686018427387907, "prefab": "fleet", "position": [20, 50], "overrides": {} } ] }"#;

/// The arena: three raiders, and a mine in their way.
const ARENA_FILE: &str = r#"{ "version": 2, "size": [200, 100], "background": [60, 0, 0],
    "assets": [], "tilesets": [], "layers": [], "tall": [],
    "grid": { "size": [4, 2], "cell": 50, "origin": [0, 0], "layer": "World",
              "solid": [0, 1, 0, 0, 0, 0, 0, 0] },
    "entities": [
      { "id": 4611686018427387915, "prefab": "raider", "position": [20, 20], "overrides": { "Raider": 1 } },
      { "id": 4611686018427387916, "prefab": "raider", "position": [20, 60], "overrides": { "Raider": 2 } },
      { "id": 4611686018427387917, "prefab": "raider", "position": [20, 80], "overrides": { "Raider": 3 } },
      { "id": 4611686018427387918, "prefab": "mine", "position": [50, 60], "overrides": {} } ] }"#;

/// The files of the game, in memory.
struct Files;

impl Source for Files {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError> {
        let text = match path.as_str() {
            "levels/campaign.klvl" => CAMPAIGN_FILE,
            "levels/arena.klvl" => ARENA_FILE,
            "data/prefabs/planet.kbj" => {
                r#"{ "name": "planet", "components": {
                    "Sprite": { "texture": "ship.qoi", "size": [20, 20] },
                    "Collider": { "shape": { "Circle": { "radius": 10 } }, "kind": "Trigger",
                                  "layer": ["World"], "mask": ["World"] } } }"#
            }
            "data/prefabs/fleet.kbj" => {
                r#"{ "name": "fleet", "components": {
                    "Player": {},
                    "Sprite": { "texture": "ship.qoi", "size": [4, 4] },
                    "Collider": { "shape": { "Circle": { "radius": 2 } },
                                  "layer": ["World"], "mask": [] } } }"#
            }
            "data/prefabs/trader.kbj" => {
                r#"{ "name": "trader", "components": {
                    "Sprite": { "texture": "ship.qoi", "size": [4, 4] },
                    "Velocity": [-30, 0],
                    "Collider": { "shape": { "Circle": { "radius": 2 } },
                                  "layer": ["World"], "mask": [] } } }"#
            }
            "data/prefabs/raider.kbj" => {
                r#"{ "name": "raider", "components": {
                    "Raider": 0,
                    "Sprite": { "texture": "ship.qoi", "size": [4, 4] },
                    "Collider": { "shape": { "Circle": { "radius": 2 } },
                                  "layer": ["World"], "mask": ["World"] } } }"#
            }
            "data/prefabs/mine.kbj" => {
                r#"{ "name": "mine", "components": {
                    "Sprite": { "texture": "ship.qoi", "size": [4, 4] },
                    "Collider": { "shape": { "Circle": { "radius": 4 } }, "kind": "Trigger",
                                  "layer": ["World"], "mask": ["World"] } } }"#
            }
            "ship.qoi" => {
                let header = Header {
                    width: 1,
                    height: 1,
                    channels: Channels::Rgba,
                    color_space: ColorSpace::Srgb,
                };
                return Ok(qoi::encode(&header, &[255; 4]).expect("one pixel"));
            }
            _ => return Err(AssetError::NotFound),
        };
        let value = json::parse(text, Limits::default()).expect("the test's JSON");
        Ok(kbj::encode(&value, Limits::default()).expect("encodable"))
    }
}

nadir::scene::reflect_enum! {
    /// What the player does.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Scene { Map, Battle }
}

impl Mode for Scene {}

nadir::scene::reflect_newtype! {
    /// A ship of the battle, by its number.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Raider(u32);
}

impl Component for Raider {}

nadir::scene::reflect_struct! {
    /// How the campaign goes, which saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    struct Campaign {
        /// The battles won.
        won: u32,
        /// The ticks left of the battle.
        left: u32,
    }
}

/// The battles begun since the program started, those of a game that was
/// loaded over included.
struct Begun(u32);

/// What a tick started from.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    mode: Scene,
    /// The levels of the main group and of the battle's.
    levels: [Option<String>; 2],
    /// Each entity with a save id: where it is, and its group.
    places: BTreeMap<u64, (Vec2, Group)>,
    /// The hash of the whole world.
    hash: u64,
    /// The trigger events of the tick before: whether one began, the trigger,
    /// and the other.
    touched: Vec<(bool, u64, u64)>,
}

/// What each tick found, in order.
#[derive(Default)]
struct Log(Vec<Found>);

/// The events of the tick, for the next one to note.
#[derive(Default)]
struct Touched(Vec<(bool, u64, u64)>);

fn note_tick(world: &World, _: &Tick) {
    let current = world.resource::<nadir::CurrentLevel>();
    let level_of = |group| {
        let level: Option<&nadir::LoadedLevel> = current.in_group(group);
        level.map(|level| level.name().to_string())
    };
    let groups = EntityGroups::new(world);
    let transforms = world.read::<Transform>();
    let ids = world.read::<SaveId>();
    let places = ids.iter().map(|(entity, id)| {
        let at = transforms.get(entity).expect("a place").position;
        (id.0, (at, groups.group(entity)))
    });
    let found = Found {
        mode: world.resource::<Modes<Scene>>().mode(),
        levels: [Group::MAIN, BATTLE].map(level_of),
        places: places.collect(),
        hash: nadir::world_hash(world),
        touched: std::mem::take(&mut world.resource_mut::<Touched>().0),
    };
    world.resource_mut::<Log>().0.push(found);
}

/// Notes which zones were entered and left. What is gone by then, as all is
/// that a load replaced, has the id 0.
fn touch(world: &World, _: &Tick) {
    let ids = world.read::<SaveId>();
    let id = |entity| ids.get(entity).map_or(0, |id| id.0);
    let mut touched = world.resource_mut::<Touched>();
    for event in world.resource::<Events<TriggerEnter>>().tick_events() {
        touched.0.push((true, id(event.trigger), id(event.other)));
    }
    for event in world.resource::<Events<TriggerExit>>().tick_events() {
        touched.0.push((false, id(event.trigger), id(event.other)));
    }
}

/// On the map: the fleet flies on, a pixel a tick.
fn fly(world: &World, _: &Tick) {
    let players = world.read::<Player>();
    let mut velocities = world.write::<Velocity>();
    for (fleet, _) in players.iter() {
        velocities.insert(fleet, Velocity(Vec2::new(60.0, 0.0)));
    }
}

/// On the map: raiders wait at the planet, once.
fn arrive(world: &World, _: &Tick) {
    let players = world.read::<Player>();
    let entered = world.resource::<Events<TriggerEnter>>();
    let mut arrived = entered.tick_events().iter();
    let arrived = arrived.any(|event| players.contains(event.other));
    if arrived && world.resource::<Campaign>().won == 0 {
        world.resource_mut::<Modes<Scene>>().set(Scene::Battle);
    }
}

/// In a battle: the raiders fly, each at a speed of its own, and it ends.
fn fight(world: &World, _: &Tick) {
    let raiders = world.read::<Raider>();
    let mut velocities = world.write::<Velocity>();
    for (ship, raider) in raiders.iter() {
        velocities.insert(ship, Velocity(Vec2::new(30.0 * raider.0 as f32, 0.0)));
    }
    let mut campaign = world.resource_mut::<Campaign>();
    campaign.left -= 1;
    if campaign.left > 0 {
        return;
    }
    if world.resource::<Begun>().0 == 1 {
        world.resource_mut::<Saves>().load("auto");
    } else {
        campaign.won += 1;
        world.resource_mut::<Modes<Scene>>().set(Scene::Map);
    }
}

/// A battle begins: the map sleeps, the arena loads, and the game is saved.
fn open_battle(world: &World, change: &ModeChange<Scene>) {
    world.resource_mut::<Begun>().0 += 1;
    if change.restored {
        // A save made in a battle brings its groups back as they were.
        return;
    }
    world.resource_mut::<Campaign>().left = BATTLE_TICKS;
    let mut groups = world.resource_mut::<Groups>();
    groups.sleep(Group::MAIN);
    groups.load_level_into("arena", BATTLE);
    world.resource_mut::<Saves>().save("auto");
}

/// A battle is over, as the next mode comes or a save is loaded.
fn close_battle(world: &World, _: &ModeChange<Scene>) {
    let mut groups = world.resource_mut::<Groups>();
    groups.wake(Group::MAIN);
    groups.unload(BATTLE);
}

/// The campaign, about to load its map, whose saves go to `folder`.
fn campaign(folder: &PathBuf, schedule: (usize, ScheduleMode)) -> App {
    let app = App::new(config(schedule))
        .insert_resource(AssetServer::with_source(Files, OnFailure::Nothing))
        .insert_resource(StateMachine::new(GameState::Loading("campaign".into())))
        .insert_resource(Begun(0))
        .insert_resource(Log::default())
        .insert_resource(Touched::default())
        .insert_resource(Campaign::default())
        .collision_layers(&["World"])
        .add_mode(Scene::Map)
        .register_component::<Raider>()
        .register_saved_resource::<Campaign>()
        .on_enter_mode(Scene::Battle, "open_battle", open_battle)
        .on_exit_mode(Scene::Battle, "close_battle", close_battle)
        .add_fixed_system(FixedStage::Input, "note_tick", note_tick)
        .add_fixed_system_in_mode_with(
            Scene::Map,
            FixedStage::Gameplay,
            "fly",
            fly,
            Access::new().reads::<Player>().writes::<Velocity>(),
        )
        .add_fixed_system_in_mode_with(
            Scene::Battle,
            FixedStage::Gameplay,
            "fight",
            fight,
            Access::new()
                .reads::<Raider>()
                .writes::<Velocity>()
                .reads_resource::<Begun>()
                .writes_resource::<Campaign>()
                .writes_resource::<Saves>()
                .writes_resource::<Modes<Scene>>(),
        )
        .add_fixed_system_with(
            FixedStage::PostMovement,
            "touch",
            touch,
            Access::new()
                .reads::<SaveId>()
                .reads_events::<TriggerEnter>()
                .reads_events::<TriggerExit>()
                .writes_resource::<Touched>(),
        )
        .add_fixed_system_in_mode_with(
            Scene::Map,
            FixedStage::PostMovement,
            "arrive",
            arrive,
            Access::new()
                .reads::<Player>()
                .reads_events::<TriggerEnter>()
                .reads_resource::<Campaign>()
                .writes_resource::<Modes<Scene>>(),
        );
    app.world().resource_mut::<Saves>().set_folder(folder);
    app
}

/// Plays the campaign for `ticks` ticks, in frames as long as `frames` says,
/// round and round, and gives what each tick found. `look` sees the game after
/// each frame.
fn play(
    schedule: (usize, ScheduleMode),
    frames: &[Duration],
    ticks: usize,
    mut look: impl FnMut(&App),
) -> Vec<Found> {
    static RUNS: AtomicU32 = AtomicU32::new(0);
    let run = RUNS.fetch_add(1, Ordering::Relaxed);
    let folder = env::temp_dir().join(format!("nadir-groups-{}-{run}", process::id()));
    let _ = fs::remove_dir_all(&folder);
    let mut app = campaign(&folder, schedule);
    for number in 0..10_000 {
        app.update(frames[number % frames.len()], &[]);
        look(&app);
        if app.world().resource::<Log>().0.len() >= ticks {
            break;
        }
    }
    let _ = fs::remove_dir_all(&folder);
    let mut log = std::mem::take(&mut app.world().resource_mut::<Log>().0);
    assert!(log.len() >= ticks, "{} ticks", log.len());
    log.truncate(ticks);
    log
}

/// How many ticks the campaign is played for: the two battles, and until the
/// fleet has left the planet behind.
const CAMPAIGN_TICKS: usize = 170;

/// Where the entities of `group` are in what a tick found.
fn of_group(found: &Found, group: Group) -> BTreeMap<u64, Vec2> {
    let places = found.places.iter();
    places
        .filter(|(_, (_, of))| *of == group)
        .map(|(&id, &(at, _))| (id, at))
        .collect()
}

#[test]
fn a_map_sleeps_through_a_battle_and_wakes_as_it_was() {
    // What each frame draws: its clear color and how many sprites.
    let mut drawn = Vec::new();
    let log = play(SCHEDULES[0], &[TICK], CAMPAIGN_TICKS, |app| {
        let frame = app.world().resource::<RenderFrame>();
        drawn.push((frame.clear, frame.sprites.len()));
    });
    let ids = |found: &Found, group| of_group(found, group).into_keys().collect::<Vec<u64>>();
    let on_the_map = [PLANET, TRADER, FLEET];
    let in_battle = [RAIDERS[0], RAIDERS[1], RAIDERS[2], MINE];

    // The fleet flies from x 20, a pixel a tick, to the planet's zone, which
    // it touches once it is 12 from its middle: at x 48, or past it.
    let begun = log.iter().position(|found| found.mode == Scene::Battle);
    let begun = begun.expect("a battle");
    assert!((28..=30).contains(&begun), "{begun}");
    let battle = BATTLE_TICKS as usize;
    let (first, rest) = log[begun..].split_at(battle);
    let (second, after) = rest.split_at(battle);
    for (tick, found) in first.iter().chain(second).enumerate() {
        assert_eq!(found.mode, Scene::Battle, "tick {tick}");
        let levels = ["campaign", "arena"].map(|name| Some(name.to_string()));
        assert_eq!(found.levels, levels);
        // The map's entities are where they were as the battle began, to the
        // bit, and nothing of it touches anything.
        assert_eq!(
            of_group(found, Group::MAIN),
            of_group(&first[0], Group::MAIN)
        );
        assert_eq!(ids(found, Group::MAIN), on_the_map);
        assert_eq!(ids(found, BATTLE), in_battle);
        // A tick's events are noted in the next: those of the map's last one
        // as the battle begins. In the first tick after the load, the pair
        // that the load took away ends, both its entities gone.
        match tick {
            0 => assert_eq!(found.touched, [(true, PLANET, FLEET)]),
            _ if tick == battle + 1 => assert_eq!(found.touched, [(false, 0, 0)]),
            _ => {
                for (_, trigger, other) in &found.touched {
                    assert!(in_battle.contains(trigger) && in_battle.contains(other));
                }
            }
        }
    }
    // The raiders fly, and one of them over the mine.
    let moved = of_group(&first[battle - 1], BATTLE);
    assert_ne!(moved, of_group(&first[0], BATTLE));
    let of_mine = |found: &[Found]| -> Vec<(bool, u64, u64)> {
        let touched = found.iter().flat_map(|found| found.touched.clone());
        touched.filter(|(_, zone, _)| *zone == MINE).collect()
    };
    assert_eq!(
        of_mine(first),
        [(true, MINE, RAIDERS[1]), (false, MINE, RAIDERS[1])]
    );

    // Lost, the battle is loaded, and goes as it did from its start.
    for (tick, (first, second)) in first.iter().zip(second).enumerate() {
        assert_eq!(first.places, second.places, "tick {tick} of the battle");
    }
    assert_eq!(of_mine(second), of_mine(first));

    // Won, it is gone, and the map goes on from where it was.
    let woken = &after[0];
    assert_eq!(woken.mode, Scene::Map);
    assert_eq!(woken.levels, [Some("campaign".to_string()), None]);
    assert_eq!(woken.places, {
        let mut before = log[begun].places.clone();
        before.retain(|_, (_, group)| *group == Group::MAIN);
        before
    });
    assert_eq!(ids(woken, Group::MAIN), on_the_map);
    let x = |found: &Found, id| found.places[&id].0.x;
    for (tick, found) in after.iter().enumerate() {
        let flown = tick as f32;
        assert!((x(found, FLEET) - x(woken, FLEET) - flown).abs() < 1e-3);
        assert!((x(found, TRADER) - x(woken, TRADER) + 0.5 * flown).abs() < 1e-3);
    }
    // No save keeps what touched what, so the fleet enters the planet's zone
    // once more as the map wakes, as after any load. It leaves it, and the
    // trader comes.
    let touched: Vec<_> = after.iter().flat_map(|it| it.touched.clone()).collect();
    assert_eq!(
        touched,
        [
            (true, PLANET, FLEET),
            (false, PLANET, FLEET),
            (true, PLANET, TRADER)
        ]
    );

    // The map is drawn while it is awake, and the arena while it is there.
    drawn.dedup();
    let loading = drawn.iter().position(|&frame| frame == (SPACE, 3));
    let loading = loading.expect("the map is drawn");
    let mut played = drawn[loading..].to_vec();
    // The loading of the save draws what the world has by then.
    played.retain(|&(clear, sprites)| (clear, sprites) != (Color::BLACK, 0));
    assert_eq!(played.first(), Some(&(SPACE, 3)));
    assert_eq!(played.get(1), Some(&(ARENA, 4)));
    assert_eq!(played.last(), Some(&(SPACE, 3)));
}

#[test]
fn a_battle_in_a_group_goes_the_same_way_whatever_the_frames_and_the_schedule() {
    /// Frames of a tick, a mix with some of none and some of several, and
    /// frames of seven ticks.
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
    let expected = play(SCHEDULES[0], PACINGS[0], CAMPAIGN_TICKS, |_| {});
    for schedule in SCHEDULES {
        for (pacing, frames) in PACINGS.iter().enumerate() {
            let log = play(schedule, frames, CAMPAIGN_TICKS, |_| {});
            for (tick, (found, expected)) in log.iter().zip(&expected).enumerate() {
                assert_eq!(
                    found, expected,
                    "{schedule:?}, pacing {pacing}, tick {tick}"
                );
            }
        }
    }
}

// -- the crowd ---------------------------------------------------------------------

/// How many ships each of the three groups has. Of each four, one is a
/// trigger, so the engine shares its loops over them among the workers: from
/// 128 entities that steer, and from 1,000 triggers, which the zones make up.
const SHIPS: usize = 120;
const ZONES: usize = 350;

/// How long the groups stand as they are, and how many turns there are.
const TURN: u64 = 15;
const TURNS: u64 = 10;

/// The side of the square that the ships cross, in pixels.
const SIDE: f32 = 800.0;

/// Where a ship heads.
#[derive(Clone, Copy)]
struct Goal(Vec2);

impl Component for Goal {}

nadir::scene::reflect_struct! {
    /// The timer of a ship.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Blink {
        ship: Option<Entity>,
    }
}

impl TimerKey for Blink {
    fn entity(&self) -> Option<Entity> {
        self.ship
    }
}

/// The ships' only stat.
struct Speed(StatId);

/// What the crowd did, folded tick by tick, and how many of each thing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Course {
    fold: u64,
    moves: u64,
    touches: u64,
    blinks: u64,
    ways: u64,
}

impl Course {
    fn fold(&mut self, parts: &[u32]) {
        for &part in parts {
            self.fold = (self.fold ^ u64::from(part)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// The groups that stand still in the turn of the tick `index`: none, one of
/// them, two, all three.
fn asleep(index: u64) -> &'static [Group] {
    const MAIN: Group = Group::MAIN;
    const TURNS: [&[Group]; 5] = [
        &[],
        &[Group(1)],
        &[MAIN, Group(2)],
        &[MAIN],
        &[MAIN, Group(1), Group(2)],
    ];
    TURNS[(index / TURN) as usize % TURNS.len()]
}

fn take_turns(world: &World, tick: &Tick) {
    let mut groups = world.resource_mut::<Groups>();
    for group in [Group::MAIN, Group(1), Group(2)] {
        if asleep(tick.index).contains(&group) {
            groups.stop(group);
        } else {
            groups.start(group);
        }
    }
}

/// Each ship whose group runs heads for its goal, then back across the
/// middle, at the speed that its stats give it, and asks for the way there.
fn head_for_goals(world: &World, tick: &Tick) {
    let groups = EntityGroups::new(world);
    let transforms = world.read::<Transform>();
    let stats = world.read::<Stats>();
    let speed = world.resource::<Speed>().0;
    let mut goals = world.write::<Goal>();
    let mut ways = world.resource_mut::<Navigation>();
    for (ship, steering) in world.write::<Steering>().iter_mut() {
        let (Some(goal), Some(at)) = (goals.get_mut(ship), transforms.get(ship)) else {
            continue;
        };
        if !groups.is_running(ship) {
            continue;
        }
        if at.position.distance(goal.0) < 20.0 {
            goal.0 = Vec2::splat(SIDE) - goal.0;
        }
        let speed = stats.get(ship).map_or(0.0, |stats| stats.value(speed));
        steering.desired = seek(at.position, goal.0, 60.0 + speed);
        if (tick.index + u64::from(ship.index())).is_multiple_of(16) {
            ways.request(ship, PathRequest::new(at.position, goal.0));
        }
    }
}

/// Each ship that blinks gets faster for a few ticks.
fn blink(world: &World, _: &Tick) {
    let speed = world.resource::<Speed>().0;
    let mut stats = world.write::<Stats>();
    let mut timers = world.resource_mut::<Timers>();
    let mut course = world.resource_mut::<Course>();
    for fired in world.resource::<Events<TimerFired<Blink>>>().tick_events() {
        let ship = fired.key.ship.expect("a ship's timer");
        course.blinks += 1;
        course.fold(&[1, ship.index(), fired.tick as u32]);
        let boost = Modifier::new(speed, Op::Flat, 9.0, SourceId(1));
        let stats = stats.get_mut(ship).expect("its stats");
        stats.add_for(5, boost, ship, &mut timers);
    }
}

/// Folds what the tick came to, and checks that no ship that stands still
/// moved, touched anything or blinked.
fn follow(world: &World, _: &Tick) {
    let groups = EntityGroups::new(world);
    let before = world.read::<PrevTransform>();
    let mut course = world.resource_mut::<Course>();
    for (ship, at) in world.read::<Transform>().iter() {
        course.fold(&[at.position.x.to_bits(), at.position.y.to_bits()]);
        let moved = before.get(ship).is_some_and(|before| before.0 != *at);
        assert!(!moved || groups.is_running(ship), "{ship:?} moved asleep");
        course.moves += u64::from(moved);
    }
    let mut touch = |kind: u32, trigger: Entity, other: Entity| {
        assert!(groups.is_running(trigger) && groups.is_running(other));
        course.fold(&[kind, trigger.index(), other.index()]);
        course.touches += 1;
    };
    for event in world.resource::<Events<TriggerEnter>>().tick_events() {
        touch(2, event.trigger, event.other);
    }
    for event in world.resource::<Events<TriggerExit>>().tick_events() {
        touch(3, event.trigger, event.other);
    }
    let speed = world.resource::<Speed>().0;
    for (ship, stats) in world.read::<Stats>().iter() {
        course.fold(&[ship.index(), stats.value(speed).to_bits()]);
    }
    let ways = world.resource::<Navigation>();
    let found = ways.paths().map(|(ship, way)| match way {
        PathResult::Found(points) => [ship.index(), points.len() as u32],
        _ => [ship.index(), 0],
    });
    let found: Vec<[u32; 2]> = found.collect();
    course.ways += found.len() as u64;
    for way in found {
        course.fold(&way);
    }
}

/// Runs the crowd under `schedule`, and gives, after each turn, the world's
/// hash and what the crowd did so far.
fn crowd(schedule: (usize, ScheduleMode)) -> Vec<(u64, Course)> {
    let mut defs = StatDefs::new();
    let speed = defs.stat("speed", Caps::NONE);
    let mut app = App::new(config(schedule))
        .add_stats(defs)
        .add_timers::<Blink>()
        .insert_resource(Speed(speed))
        .insert_resource(Course::default())
        .add_fixed_system_with(
            FixedStage::Input,
            "take_turns",
            take_turns,
            Access::new().writes_resource::<Groups>(),
        )
        .add_fixed_system_with(
            FixedStage::Gameplay,
            "head_for_goals",
            head_for_goals,
            Access::new()
                .reads::<Group>()
                .reads::<Parent>()
                .reads_resource::<Groups>()
                .reads::<Transform>()
                .reads::<Stats>()
                .reads_resource::<Speed>()
                .writes::<Goal>()
                .writes::<Steering>()
                .writes_resource::<Navigation>(),
        )
        .add_fixed_system_with(
            FixedStage::PostMovement,
            "blink",
            blink,
            Access::new()
                .reads_resource::<Speed>()
                .reads_events::<TimerFired<Blink>>()
                .writes::<Stats>()
                .writes_resource::<Timers>()
                .writes_resource::<Course>(),
        )
        .add_fixed_system(FixedStage::PostMovement, "follow", follow);
    let world = app.world_mut();
    world.register::<Goal>();
    let cells = (SIDE / 32.0) as u32;
    let mut grid = TileGrid::new(cells, cells, 32.0, Vec2::ZERO);
    let mut rng = Pcg32::new(0x6772_6f75, 0);
    for _ in 0..40 {
        let wall = IVec2::new(rng.range(0..cells as i32), rng.range(0..cells as i32));
        grid.set_solid(wall, true);
    }
    world.resource_mut::<Navigation>().set_grid(Some(grid));
    let mut anywhere = || Vec2::new(rng.range(0.0..SIDE), rng.range(0.0..SIDE));
    for index in 0..3 * (SHIPS + ZONES) {
        let group = Group((index % 3) as u16);
        let circle = Shape::Circle { radius: 6.0 };
        if index >= 3 * SHIPS {
            world
                .spawn()
                .with(Transform::at(anywhere()))
                .with(Collider::trigger(circle))
                .with(group);
            continue;
        }
        let stats = Stats::new(&world.resource());
        let at = Transform::at(anywhere());
        let ship = world
            .spawn()
            .with(at)
            .with(PrevTransform(at))
            .with(Collider::solid(circle))
            .with(Steering {
                horizon: 0.5,
                ..Steering::new(7.0)
            })
            .with(Goal(anywhere()))
            .with(stats)
            .with(group)
            .id();
        let every = 9 + index as u64 % 7;
        let mut timers = world.resource_mut::<Timers>();
        timers.schedule_every(every, Blink { ship: Some(ship) });
    }
    let turns = (0..TURNS).map(|_| {
        for _ in 0..TURN {
            app.update(TICK, &[]);
        }
        (app.world_hash(), *app.world().resource::<Course>())
    });
    turns.collect()
}

#[test]
fn groups_that_stop_and_start_by_turns_go_the_same_way_under_both_schedules() {
    // The runs share the machine, so that the test takes as long as the
    // slowest of them.
    let runs = thread::scope(|scope| {
        let runs = SCHEDULES.map(|schedule| scope.spawn(move || crowd(schedule)));
        runs.map(|run| run.join().expect("the run went well"))
    });
    let did = |(_, course): &(u64, Course)| [course.moves, course.touches, course.blinks];
    // Every part of it did something, in each turn but the last of each five,
    // in which all stand still.
    let mut before = [0; 3];
    for (turn, after) in runs[0].iter().enumerate() {
        let after = did(after);
        for (before, after) in before.iter().zip(after) {
            assert_eq!(*before < after, turn % 5 != 4, "turn {turn}: {after}");
        }
        before = after;
    }
    let last = runs[0].last().expect("turns").1;
    assert!(last.touches > 1_000 && last.blinks > 1_000, "{last:?}");
    assert!(last.ways > 1_000, "{last:?}");
    for (run, schedule) in runs.iter().zip(SCHEDULES) {
        assert_eq!(run, &runs[0], "{schedule:?}");
    }
}
