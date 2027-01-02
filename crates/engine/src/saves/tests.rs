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

//! The saves of an app: a game saved and loaded through its level, a
//! backup read when the file is damaged, the saves and loads that fail, and
//! the saves that a thread writes while the game goes on.

use std::fs;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use nadir_codec::level::MIN_ID;
use nadir_core::Vec2;
use nadir_core::time::Frame;
use nadir_ecs::{Component, FixedStage, FrameStage};
use nadir_scene::{SaveIds, temp_path};

use super::*;
use crate::disk::tests::{BusyDisk, begun, caught_up, waits_its_turn};
use crate::disk::{DiskThread, LOCK_FILE};
use crate::level::tests::app as level_app;
use crate::regular_file::tests::{make_fifo, within_a_while};
use crate::{
    App, Collider, Config, Facing, Player, TickStats, TimeScale, Transform, Velocity, unload_level,
};

mod in_groups;

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

nadir_scene::reflect_struct! {
    /// A game's component that saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Health {
        current: i32,
    }
}

impl Component for Health {}

nadir_scene::reflect_newtype! {
    /// A game's resource that saves keep.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Gold(i32);
}

/// The save events the game's systems heard: `tick` or `frame`, and the
/// event.
#[derive(Default)]
struct Heard(Vec<(&'static str, SaveEvent)>);

fn hear_tick(world: &World, _tick: &Tick) {
    let events = world.resource::<Events<SaveEvent>>().tick_events().to_vec();
    let mut heard = world.resource_mut::<Heard>();
    heard
        .0
        .extend(events.into_iter().map(|event| ("tick", event)));
}

fn hear_frame(world: &World, _frame: &Frame) {
    let events = world
        .resource::<Events<SaveEvent>>()
        .frame_events()
        .to_vec();
    let mut heard = world.resource_mut::<Heard>();
    heard
        .0
        .extend(events.into_iter().map(|event| ("frame", event)));
}

/// What the game's enter system of `InGame` saw of [`Saves::loading`],
/// each time the game entered from a loading.
#[derive(Default)]
struct Entered(Vec<Option<String>>);

/// As the game enters from a loading: spawns a new game's hero, of a save
/// id the world gives out, at (1, 2), standing, facing right, at full
/// health.
fn spawn_hero(world: &World, transition: &Transition) {
    if !matches!(transition.from, Some(GameState::Loading(_))) {
        return;
    }
    let loading = world.resource::<Saves>().loading().map(str::to_string);
    world.resource_mut::<Entered>().0.push(loading);
    let id = world.resource_mut::<SaveIds>().assign();
    world
        .commands()
        .spawn()
        .with(id)
        .with(Player)
        .with(Transform::at(Vec2::new(1.0, 2.0)))
        .with(Velocity(Vec2::ZERO))
        .with(Facing::Right)
        .with(Health { current: 10 });
}

/// A game that plays the level `meadow` (`level.rs`'s), with a hero, its
/// health and its gold saved, its slots in a folder of its own for the
/// test `test`: the app and the folder.
fn game(test: &str) -> (App, PathBuf) {
    let folder = std::env::temp_dir().join(format!("nadir-saves-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let app = level_app(true)
        .register_saved_component::<Health>()
        .register_saved_resource::<Gold>()
        .insert_resource(Gold(0))
        .insert_resource(Heard::default())
        .insert_resource(Entered::default())
        .insert_resource(StateMachine::new(GameState::Loading(LevelId::new(
            "meadow",
        ))))
        .on_enter(StateKind::InGame, "spawn_hero", spawn_hero)
        .add_fixed_system(FixedStage::Gameplay, "hear_tick", hear_tick)
        .add_frame_system(FrameStage::Ui, "hear_frame", hear_frame);
    app.world().resource_mut::<Saves>().set_folder(&folder);
    (app, folder)
}

/// Runs a frame, then frames until the game is in `InGame` with no load
/// waiting: through a level's loading.
fn play(app: &mut App) {
    app.update(TICK, &[]);
    for _ in 0..8 {
        let world = app.world();
        let playing = world.resource::<StateMachine>().is(StateKind::InGame)
            && world.resource::<Saves>().loading().is_none();
        if playing {
            return;
        }
        app.update(TICK, &[]);
    }
    panic!("the game did not get to InGame");
}

/// What the game heard since this was last asked.
fn heard(app: &App) -> Vec<(&'static str, SaveEvent)> {
    std::mem::take(&mut app.world().resource_mut::<Heard>().0)
}

/// The entity of `id`, if one has it.
fn of_id(app: &App, id: u64) -> Option<Entity> {
    let ids = app.world().read::<SaveId>();
    ids.iter()
        .find(|(_, saved)| saved.0 == id)
        .map(|(entity, _)| entity)
}

/// The players.
fn heroes(app: &App) -> Vec<Entity> {
    app.world().read::<Player>().entities().to_vec()
}

fn saves(app: &App) -> nadir_ecs::ResMut<'_, Saves> {
    app.world().resource_mut::<Saves>()
}

#[test]
fn a_game_saved_and_loaded_comes_back_over_its_level() {
    let (mut app, folder) = game("round_trip");
    play(&mut app);
    assert_eq!(app.world().resource::<Entered>().0, [None]);
    let level = app.world().resource::<CurrentLevel>().entities().to_vec();
    let [tall, stone, moved] = level[..] else {
        panic!("the tall tile and two stones: {level:?}");
    };
    // The level's entities have the ids the level gives them.
    assert_eq!(of_id(&app, MIN_ID + 1), Some(stone));
    assert_eq!(of_id(&app, MIN_ID + 2), Some(moved));
    assert!(!app.world().read::<SaveId>().contains(tall));

    // The hero, hurt and turned, with a child that follows them; a stone
    // pushed and the other broken; gold found.
    let &[hero] = &heroes(&app)[..] else {
        panic!("one hero");
    };
    let child_id = app.world().resource_mut::<SaveIds>().assign();
    let child = app
        .world_mut()
        .spawn()
        .with(child_id)
        .with(Parent {
            entity: hero,
            offset: Vec2::new(0.0, -8.0),
            rotation: 0.0,
        })
        .with(Transform::default())
        .id();
    {
        let world = app.world();
        world
            .write::<Health>()
            .get_mut(hero)
            .expect("health")
            .current = 4;
        world
            .write::<Transform>()
            .get_mut(hero)
            .expect("a place")
            .position = Vec2::new(30.0, 40.0);
        *world.write::<Facing>().get_mut(hero).expect("a facing") = Facing::Left;
        world
            .write::<Transform>()
            .get_mut(moved)
            .expect("a place")
            .position = Vec2::new(12.0, 12.0);
        world.resource_mut::<Gold>().0 = 7;
    }
    app.world_mut().despawn(stone);
    let next_id = app.world().resource::<SaveIds>().next_id();

    saves(&app).save("slot1");
    app.update(TICK, &[]);
    let path = saves(&app).path("slot1").expect("a slot's file");
    assert_eq!(path, folder.join("slot1.ksav"));
    assert!(path.is_file() && saves(&app).exists("slot1"));
    assert!(!saves(&app).exists("slot2"));
    // The tick after, and its frame, hear of it.
    app.update(TICK, &[]);
    let saved = SaveEvent::Saved {
        slot: "slot1".to_string(),
    };
    assert_eq!(heard(&app), [("tick", saved.clone()), ("frame", saved)]);

    // Play on: the hero walks away, healed, the child gone, the gold spent.
    {
        let world = app.world();
        world
            .write::<Health>()
            .get_mut(hero)
            .expect("health")
            .current = 9;
        world
            .write::<Transform>()
            .get_mut(hero)
            .expect("a place")
            .position = Vec2::new(99.0, 99.0);
        world.resource_mut::<Gold>().0 = 0;
    }
    app.world_mut().despawn(child);

    saves(&app).load("slot1");
    play(&mut app);
    // The enter system ran before the save was restored, and knew of it.
    assert_eq!(
        app.world().resource::<Entered>().0,
        [None, Some("slot1".to_string())]
    );
    let loaded = SaveEvent::Loaded {
        slot: "slot1".to_string(),
        from_backup: None,
    };
    assert_eq!(heard(&app), [("tick", loaded.clone()), ("frame", loaded)]);

    // One hero, the saved one, in a new entity: its saved components, and
    // not the velocity, which saves do not keep.
    let world = app.world();
    let &[hero] = &heroes(&app)[..] else {
        panic!("one hero: {:?}", heroes(&app));
    };
    assert_eq!(
        world.read::<Transform>().get(hero).map(|t| t.position),
        Some(Vec2::new(30.0, 40.0))
    );
    assert_eq!(
        world.read::<Health>().get(hero),
        Some(&Health { current: 4 })
    );
    assert_eq!(world.read::<Facing>().get(hero), Some(&Facing::Left));
    assert!(!world.read::<Velocity>().contains(hero));
    // The child is back, and follows the new hero.
    let child = of_id(&app, child_id.0).expect("the child");
    assert_eq!(
        world.read::<Parent>().get(child),
        Some(&Parent {
            entity: hero,
            offset: Vec2::new(0.0, -8.0),
            rotation: 0.0,
        })
    );
    // The broken stone stays broken; the pushed one is where it was pushed,
    // with its prefab's collider and the level's override of its offset.
    assert_eq!(of_id(&app, MIN_ID + 1), None);
    let moved = of_id(&app, MIN_ID + 2).expect("the pushed stone");
    assert_eq!(
        world.read::<Transform>().get(moved).map(|t| t.position),
        Some(Vec2::new(12.0, 12.0))
    );
    let colliders = world.read::<Collider>();
    let collider = colliders.get(moved).expect("its prefab's collider");
    assert_eq!(collider.0.offset, Vec2::new(0.0, -4.0));
    drop(colliders);
    assert_eq!(*world.resource::<Gold>(), Gold(7));
    assert_eq!(world.resource::<SaveIds>().next_id(), next_id);
    // The level holds its tall tile, made again, and the restored stone.
    let level = world.resource::<CurrentLevel>().entities().to_vec();
    assert_eq!(level.len(), 2, "{level:?}");
    assert_eq!(level[1], moved);

    // So the next level's load takes the stone away with it.
    unload_level(app.world_mut());
    assert!(!app.world().is_alive(moved));
    assert!(app.world().is_alive(hero));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_damaged_save_is_read_from_its_backup_and_says_why() {
    let (mut app, folder) = game("backup");
    play(&mut app);
    app.world().resource_mut::<Gold>().0 = 1;
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    app.world().resource_mut::<Gold>().0 = 2;
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    let path = saves(&app).path("slot1").expect("the file");
    let mut bytes = fs::read(&path).expect("the save");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&path, bytes).expect("damage it");
    heard(&app);

    saves(&app).load("slot1");
    play(&mut app);
    // The save before the last.
    assert_eq!(*app.world().resource::<Gold>(), Gold(1));
    let events = heard(&app);
    let [
        (
            "tick",
            SaveEvent::Loaded {
                slot,
                from_backup: Some(why),
            },
        ),
        _,
    ] = &events[..]
    else {
        panic!("a load from the backup: {events:?}");
    };
    assert_eq!(slot, "slot1");
    assert!(why.contains("damaged: its CRC-32"), "{why}");
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_or_load_that_cannot_be_made_says_why_and_changes_nothing() {
    let (mut app, folder) = game("failures");
    play(&mut app);
    let hero = heroes(&app)[0];

    // No save in the slot.
    saves(&app).load("nothing");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    let events = heard(&app);
    let [
        (
            "tick",
            SaveEvent::LoadFailed {
                slot,
                missing: true,
                ..
            },
        ),
        _,
    ] = &events[..]
    else {
        panic!("a load of nothing: {events:?}");
    };
    assert_eq!(slot, "nothing");
    assert!(app.world().resource::<StateMachine>().is(StateKind::InGame));
    assert_eq!(heroes(&app), [hero]);

    // A name that is not a slot's, to save to or to load.
    for name in ["Slot1", "", "../slot", &"a".repeat(65)] {
        assert_eq!(saves(&app).path(name), None, "{name:?}");
        saves(&app).save(name);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let events = heard(&app);
        let [("tick", SaveEvent::SaveFailed { reason, .. }), _] = &events[..] else {
            panic!("a save to {name:?}: {events:?}");
        };
        assert!(reason.contains("is not a slot's name"), "{reason}");
    }
    assert!(!folder.exists(), "nothing written");

    // A child saved whose parent is not.
    let unsaved = app.world_mut().spawn().with(Transform::default()).id();
    let id = app.world().resource_mut::<SaveIds>().assign();
    let _child = app
        .world_mut()
        .spawn()
        .with(id)
        .with(Parent {
            entity: unsaved,
            offset: Vec2::ZERO,
            rotation: 0.0,
        })
        .id();
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    let events = heard(&app);
    let [("tick", SaveEvent::SaveFailed { reason, .. }), _] = &events[..] else {
        panic!("a save of an unsaved parent: {events:?}");
    };
    assert!(
        reason.contains("has a `Parent` whose entity has no `SaveId`, or is despawned"),
        "{reason}"
    );
    assert!(!folder.join("slot1.ksav").exists());

    // An app that runs without `App::run` has no folder.
    let mut bare = App::new(Config::default())
        .insert_resource(Heard::default())
        .add_fixed_system(FixedStage::Gameplay, "hear_tick", hear_tick)
        .add_frame_system(FrameStage::Ui, "hear_frame", hear_frame);
    assert_eq!(saves(&bare).folder(), None);
    saves(&bare).save("slot1");
    bare.update(TICK, &[]);
    bare.update(TICK, &[]);
    let events = heard(&bare);
    let [("tick", SaveEvent::SaveFailed { reason, .. }), _] = &events[..] else {
        panic!("a save with no folder: {events:?}");
    };
    assert!(reason.contains("no folder"), "{reason}");
}

#[test]
fn a_load_whose_loading_the_game_leaves_fails_and_no_save_is_made_while_loading() {
    let (app, folder) = game("left");
    let mut app =
        app.add_frame_system_in(StateKind::Loading, FrameStage::Ui, "save", |world, _| {
            world.resource_mut::<Saves>().save("during");
        });
    play(&mut app);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    heard(&app);

    saves(&app).load("slot1");
    // The tick reads the save, and the game goes to the level's loading,
    // whose frame asks for a save, which is refused.
    app.update(TICK, &[]);
    assert_eq!(saves(&app).loading(), Some("slot1"));
    assert!(!folder.join("during.ksav").exists());
    // The game goes to its main menu before the level loads.
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::MainMenu);
    app.update(TICK, &[]);
    assert_eq!(saves(&app).loading(), None);
    let events = heard(&app);
    let reasons: Vec<String> = events
        .iter()
        .filter(|(at, _)| *at == "tick")
        .map(|(_, event)| match event {
            SaveEvent::SaveFailed { slot, reason } => format!("save {slot}: {reason}"),
            SaveEvent::LoadFailed { slot, reason, .. } => format!("load {slot}: {reason}"),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        reasons,
        [
            "save during: the game is loading a level",
            "load slot1: the game went to MainMenu before the level `meadow` loaded",
        ]
    );
    assert!(
        app.world()
            .resource::<StateMachine>()
            .is(StateKind::MainMenu)
    );
    let _ = fs::remove_dir_all(&folder);
}

/// Six ticks in one frame, in two, in one for each, and with frames of none
/// among them.
const PACINGS: [&[u32]; 5] = [&[6], &[2, 4], &[4, 2], &[1; 6], &[0, 0, 1, 0, 3, 2]];

/// A game in play, of no level, each of whose ticks earns a coin: its slots
/// are in a folder of the test `test`.
fn earning(test: &str) -> (App, PathBuf) {
    let folder = folder_for(test);
    let app = App::new(Config::default())
        .register_saved_resource::<Gold>()
        .insert_resource(Gold(0))
        .insert_resource(StateMachine::new(GameState::InGame))
        .add_fixed_system(FixedStage::Gameplay, "earn", |world, _| {
            world.resource_mut::<Gold>().0 += 1;
        });
    saves(&app).set_folder(&folder);
    (app, folder)
}

fn go(world: &World, next: GameState) {
    world.resource_mut::<StateMachine>().set(next);
}

/// The gold in the save of the slot `slot`.
#[track_caller]
fn gold_in(app: &App, slot: &str) -> Value {
    let path = saves(app).path(slot).expect("a slot's file");
    let save = read_file(&path, Limits::default()).expect("the save");
    let gold = save
        .data
        .globals
        .into_iter()
        .find(|(name, _)| name == "Gold");
    gold.expect("its gold").1
}

#[test]
fn a_save_that_enter_and_exit_systems_ask_for_is_made_before_the_next_tick() {
    for frames in PACINGS {
        let (app, folder) = earning("as_it_pauses");
        let mut app = app
            .on_enter(StateKind::Paused, "save", |world, _| {
                world.resource_mut::<Saves>().save("as_it_pauses");
            })
            .on_exit(StateKind::Paused, "save", |world, _| {
                world.resource_mut::<Saves>().save("as_it_goes_on");
            })
            .add_fixed_system(FixedStage::Input, "pause", |world, tick| match tick.index {
                1 => go(world, GameState::Paused),
                3 => go(world, GameState::InGame),
                _ => {}
            });
        for &ticks in frames {
            app.update(TICK * ticks, &[]);
            assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
        }
        // After the ticks 0 and 1, and after the ticks 2 and 3 too.
        assert_eq!(gold_in(&app, "as_it_pauses"), Value::Int(2), "{frames:?}");
        assert_eq!(gold_in(&app, "as_it_goes_on"), Value::Int(4), "{frames:?}");
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_load_that_an_enter_system_asks_for_is_made_before_the_next_tick() {
    /// The gold that each tick starts with.
    #[derive(Default)]
    struct Purse(Vec<i32>);
    for frames in PACINGS {
        let (app, folder) = earning("try_again");
        let mut app = app
            .insert_resource(Purse::default())
            // The pause menu's "Try again".
            .on_enter(StateKind::InGame, "try_again", |world, transition| {
                if transition.from == Some(GameState::Paused) {
                    world.resource_mut::<Saves>().load("slot1");
                }
            })
            .add_fixed_system(FixedStage::Input, "play", |world, tick| {
                let gold = world.resource::<Gold>().0;
                world.resource_mut::<Purse>().0.push(gold);
                match tick.index {
                    0 => world.resource_mut::<Saves>().save("slot1"),
                    2 => go(world, GameState::Paused),
                    3 => go(world, GameState::InGame),
                    _ => {}
                }
            });
        for &ticks in frames {
            app.update(TICK * ticks, &[]);
            assert_eq!(app.world().resource::<TickStats>().ticks, ticks);
        }
        // The save, of one coin, is there again from the tick 4 on.
        assert_eq!(
            app.world().resource::<Purse>().0,
            [0, 1, 2, 3, 1, 2],
            "{frames:?}"
        );
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_save_asked_for_as_a_level_comes_into_play_is_made_before_its_first_tick() {
    let (app, folder) = game("as_a_level_starts");
    let mut app = app
        .on_enter(StateKind::InGame, "autosave", |world, _| {
            world.resource_mut::<Saves>().save("auto");
        })
        .add_fixed_system(FixedStage::Gameplay, "earn", |world, _| {
            world.resource_mut::<Gold>().0 += 1;
        });
    // The entities saved: the hero and the two stones of the level.
    let entities = |app: &App| {
        let path = saves(app).path("auto").expect("a slot's file");
        let save = read_file(&path, Limits::default()).expect("the save");
        save.data.entities.len()
    };
    // A new game's, before its first coin.
    play(&mut app);
    assert_eq!((gold_in(&app, "auto"), entities(&app)), (Value::Int(0), 3));
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    assert_eq!(gold_in(&app, "slot1"), Value::Int(2));
    app.update(TICK * 3, &[]);
    // A save's, with the world that the save brought back.
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!((gold_in(&app, "auto"), entities(&app)), (Value::Int(2), 3));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_asked_for_as_the_game_leaves_for_a_level_is_refused() {
    let (app, folder) = game("as_it_leaves");
    let mut app = app.on_exit(StateKind::InGame, "autosave", |world, _| {
        world.resource_mut::<Saves>().save("auto");
    });
    play(&mut app);
    go(app.world(), GameState::Loading(LevelId::new("meadow")));
    play(&mut app);
    let refused = SaveEvent::SaveFailed {
        slot: "auto".to_string(),
        reason: "the game is loading a level".to_string(),
    };
    assert_eq!(heard(&app), [("tick", refused.clone()), ("frame", refused)]);
    assert!(!saves(&app).exists("auto"));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_asked_for_between_two_frames_waits_for_its_tick_though_a_system_saves_first() {
    // A frame of a tick, and one of none, at whose end it is made.
    for ticks in [1, 0] {
        let (app, folder) = earning("between_frames");
        let mut app = app.on_enter(StateKind::Paused, "save", |world, _| {
            world.resource_mut::<Saves>().save("as_it_pauses");
        });
        app.update(TICK, &[]);
        saves(&app).save("slot1");
        go(app.world(), GameState::Paused);
        app.update(TICK * ticks, &[]);
        assert_eq!(gold_in(&app, "as_it_pauses"), Value::Int(1));
        assert_eq!(gold_in(&app, "slot1"), Value::Int(1 + i64::from(ticks)));
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_save_asked_for_between_two_frames_as_a_level_loads_is_of_its_play() {
    let (mut app, folder) = game("as_a_level_loads");
    let in_state = |app: &App, kind| app.world().resource::<StateMachine>().is(kind);
    app.update(TICK, &[]);
    assert!(in_state(&app, StateKind::Loading));
    saves(&app).save("slot1");
    // The level loads, and the game plays a tick of it.
    app.update(TICK, &[]);
    assert!(in_state(&app, StateKind::InGame));
    assert!(saves(&app).exists("slot1"));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_of_no_level_is_restored_between_ticks() {
    let folder = std::env::temp_dir().join(format!("nadir-saves-no-level-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let mut app = App::new(Config {
        version: "2.1.0".to_string(),
        ..Config::default()
    })
    .insert_resource(Heard::default())
    .add_fixed_system(FixedStage::Gameplay, "hear_tick", hear_tick)
    .add_frame_system(FrameStage::Ui, "hear_frame", hear_frame);
    saves(&app).set_folder(&folder);
    let id = app.world().resource_mut::<SaveIds>().assign();
    let hero = app
        .world_mut()
        .spawn()
        .with(id)
        .with(Player)
        .with(Transform::at(Vec2::new(3.0, 4.0)))
        .id();
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    let save = read_file(&folder.join("slot1.ksav"), Limits::default()).expect("the save");
    assert_eq!(save.header.game_version, "2.1.0");
    assert_eq!(saved_level(&save.data), Ok(None));
    app.world_mut().despawn(hero);

    saves(&app).load("slot1");
    app.update(TICK, &[]);
    // Restored after the tick that asked, with no loading.
    assert!(app.world().resource::<StateMachine>().is(StateKind::Boot));
    let &[hero] = &heroes(&app)[..] else {
        panic!("one hero");
    };
    assert_eq!(
        app.world()
            .read::<Transform>()
            .get(hero)
            .map(|t| t.position),
        Some(Vec2::new(3.0, 4.0))
    );
    app.update(TICK, &[]);
    let loaded = SaveEvent::Loaded {
        slot: "slot1".to_string(),
        from_backup: None,
    };
    assert_eq!(
        heard(&app),
        [
            (
                "tick",
                SaveEvent::Saved {
                    slot: "slot1".to_string()
                }
            ),
            (
                "frame",
                SaveEvent::Saved {
                    slot: "slot1".to_string()
                }
            ),
            ("tick", loaded.clone()),
            ("frame", loaded),
        ]
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn the_engine_s_components_saves_keep_are_marked_saved() {
    let app = App::new(Config::default());
    let registry = app.world().resource::<TypeRegistry>();
    let saved: Vec<&str> = registry
        .iter()
        .filter(|registration| registration.is_saved())
        .map(|registration| registration.name())
        .collect();
    assert_eq!(
        saved,
        [
            "Transform",
            "Player",
            "Facing",
            "Parent",
            "TimeScale",
            "Group"
        ]
    );
    let resources: Vec<&str> = registry.resources().map(|r| r.name()).collect();
    assert_eq!(resources, ["SavedLevel", "SavedGroups"]);
}

#[test]
fn a_save_names_its_level_by_a_level_s_name_or_none() {
    let with = |level: Value| {
        let mut data = SaveData::new(1);
        data.globals.push(("SavedLevel".to_string(), level));
        data
    };
    assert_eq!(saved_level(&SaveData::new(1)), Ok(None));
    assert_eq!(saved_level(&with(Value::String(String::new()))), Ok(None));
    assert_eq!(
        saved_level(&with(Value::String("meadow_2".to_string()))),
        Ok(Some("meadow_2".to_string()))
    );
    for bad in [Value::String("../meadow".to_string()), Value::Int(3)] {
        let error = saved_level(&with(bad)).expect_err("not a level's name");
        assert!(
            error.starts_with("its level, `globals.SavedLevel`, is not a level's name"),
            "{error}"
        );
    }
}

#[test]
fn a_name_windows_keeps_for_a_device_is_not_a_slot_s_name() {
    let folder = std::env::temp_dir().join(format!("nadir-saves-devices-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let mut app = App::new(Config::default())
        .insert_resource(Heard::default())
        .add_fixed_system(FixedStage::Gameplay, "hear_tick", hear_tick);
    saves(&app).set_folder(&folder);
    let ports = (1..=9).flat_map(|n| [format!("com{n}"), format!("lpt{n}")]);
    let devices: Vec<String> = ["con", "prn", "aux", "nul"]
        .map(str::to_string)
        .into_iter()
        .chain(ports)
        .collect();
    assert_eq!(devices.len(), 22);
    for name in &devices {
        assert_eq!(saves(&app).path(name), None, "{name}");
        assert!(!saves(&app).exists(name), "{name}");
        // Made after the tick that asks, and told of in the next.
        saves(&app).save(name);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let events = heard(&app);
        let [("tick", SaveEvent::SaveFailed { slot, reason })] = &events[..] else {
            panic!("a save to {name}: {events:?}");
        };
        assert_eq!(slot, name);
        assert_eq!(
            *reason,
            format!(
                "{name:?} is not a slot's name: 1 to 64 lowercase letters, digits, `_` and `-`, \
                 and not a name Windows keeps for a device, such as `con` or `com1`"
            )
        );
        saves(&app).load(name);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        let events = heard(&app);
        let [("tick", SaveEvent::LoadFailed { missing: false, .. })] = &events[..] else {
            panic!("a load of {name}: {events:?}");
        };
    }
    assert!(!folder.exists(), "nothing written");
    // Names that only start like a device's are slots' names.
    for name in [
        "con1", "console", "com0", "com10", "lpt", "nul-2", "aux_x", "prn9",
    ] {
        assert_eq!(
            saves(&app).path(name),
            Some(folder.join(format!("{name}.ksav"))),
            "{name}"
        );
    }
}

#[test]
fn what_a_save_names_as_its_level_is_quoted_short_when_no_level_has_that_name() {
    let with = |level: Value| {
        let mut data = SaveData::new(1);
        data.globals.push(("SavedLevel".to_string(), level));
        data
    };
    let refused = "its level, `globals.SavedLevel`, is not a level's name: ";
    // Short, it is quoted whole, as compact JSON.
    assert_eq!(
        saved_level(&with(Value::String("../meadow".to_string()))),
        Err(format!("{refused}\"../meadow\""))
    );
    // A list of a million values is quoted by its first 64 characters.
    let list = Value::Array(vec![Value::Int(1); 1_000_000]);
    let start: String = format!("[{}", "1,".repeat(40)).chars().take(64).collect();
    assert_eq!(saved_level(&with(list)), Err(format!("{refused}{start}…")));
    // The longest name whose file's path is an asset path, 1,024 bytes, is
    // a level's; one more byte is not, and is quoted short.
    let longest = "a".repeat(1024 - "levels/".len() - ".klvl".len());
    assert_eq!(longest.len(), 1012);
    assert_eq!(
        saved_level(&with(Value::String(longest.clone()))),
        Ok(Some(longest))
    );
    for length in [1013, 1024 * 1024] {
        assert_eq!(
            saved_level(&with(Value::String("a".repeat(length)))),
            Err(format!("{refused}\"{}…", "a".repeat(63))),
            "{length}"
        );
    }
}

/// The engine's version 1 save fixture, `tests/saves/v1.ksav`: written by
/// `Saves::save` at commit 8556768, of version 0.5.0, before entities
/// turned (M13.1), so with no rotation in its `Transform` or its `Parent`.
/// It holds a hero, a `Player` at (3, 4) facing left, of id 1, and a child
/// of id 2 at offset (0, -8) from the hero, at (3, -4).
fn version_1_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saves/v1.ksav")
}

/// A folder of its own for the test `test`, emptied.
fn folder_for(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nadir-saves-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).expect("make the test's folder");
    folder
}

#[test]
fn the_version_1_fixture_loads_with_every_rotation_0() {
    let save = read_file(&version_1_fixture(), Limits::default()).expect("the fixture");
    assert_eq!(save.header.version, 1);
    assert_eq!(save.header.game_version, "0.5.0");
    let folder = folder_for("v1_fixture");
    fs::copy(version_1_fixture(), folder.join("v1.ksav")).expect("copy the fixture");
    let mut app = App::new(Config::default());
    saves(&app).set_folder(&folder);
    saves(&app).load("v1");
    app.update(TICK, &[]);
    let hero = of_id(&app, 1).expect("the hero");
    let child = of_id(&app, 2).expect("the child");
    let world = app.world();
    let transforms = world.read::<Transform>();
    assert_eq!(
        transforms.get(hero),
        Some(&Transform {
            position: Vec2::new(3.0, 4.0),
            rotation: 0.0,
        })
    );
    assert_eq!(
        transforms.get(child),
        Some(&Transform {
            position: Vec2::new(3.0, -4.0),
            rotation: 0.0,
        })
    );
    assert_eq!(
        world.read::<Parent>().get(child),
        Some(&Parent {
            entity: hero,
            offset: Vec2::new(0.0, -8.0),
            rotation: 0.0,
        })
    );
    assert_eq!(world.read::<Facing>().get(hero), Some(&Facing::Left));
    drop(transforms);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_turned_entity_and_its_turned_child_keep_their_rotations_through_a_save() {
    let folder = folder_for("turned");
    let mut app = App::new(Config::default());
    saves(&app).set_folder(&folder);
    let hero_id = app.world().resource_mut::<SaveIds>().assign();
    let child_id = app.world().resource_mut::<SaveIds>().assign();
    let turned_hero = Transform {
        position: Vec2::new(3.0, 4.0),
        rotation: 2.5,
    };
    let world = app.world_mut();
    let hero = world
        .spawn()
        .with(hero_id)
        .with(Player)
        .with(turned_hero)
        .id();
    world
        .spawn()
        .with(child_id)
        .with(Transform::default())
        .with(Parent {
            entity: hero,
            offset: Vec2::new(0.0, -8.0),
            rotation: -0.75,
        });
    // The tick places the child, then the save is written.
    app.update(TICK, &[]);
    let child = of_id(&app, child_id.0).expect("the child");
    let turned_child = *app.world().read::<Transform>().get(child).expect("placed");
    assert_eq!(turned_child.rotation, 2.5 - 0.75);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    let save = read_file(&folder.join("slot1.ksav"), Limits::default()).expect("the save");
    let written = |id: u64, component: &str| {
        save.data
            .entities
            .iter()
            .find(|entity| entity.id == id)
            .and_then(|entity| {
                entity
                    .components
                    .iter()
                    .find(|(name, _)| name == component)
                    .map(|(_, value)| value.clone())
            })
    };
    // Written with the rotations, as numbers.
    let rotation_of = |value: Option<Value>| {
        value
            .as_ref()
            .and_then(Value::as_object)
            .and_then(|members| members.iter().find(|(name, _)| name == "rotation"))
            .map(|(_, value)| value.clone())
    };
    assert_eq!(
        rotation_of(written(hero_id.0, "Transform")),
        Some(Value::Float(2.5))
    );
    assert_eq!(
        rotation_of(written(child_id.0, "Parent")),
        Some(Value::Float(-0.75))
    );

    let world = app.world_mut();
    world.despawn(hero);
    world.despawn(child);
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    let hero = of_id(&app, hero_id.0).expect("the hero again");
    let child = of_id(&app, child_id.0).expect("the child again");
    let world = app.world();
    assert_eq!(world.read::<Transform>().get(hero), Some(&turned_hero));
    assert_eq!(world.read::<Transform>().get(child), Some(&turned_child));
    assert_eq!(
        world.read::<Parent>().get(child),
        Some(&Parent {
            entity: hero,
            offset: Vec2::new(0.0, -8.0),
            rotation: -0.75,
        })
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_slowed_entity_comes_back_slowed_from_a_save() {
    let folder = folder_for("slowed");
    let mut app = App::new(Config::default());
    saves(&app).set_folder(&folder);
    let ids = [0.5, 0.0].map(|scale| {
        let id = app.world().resource_mut::<SaveIds>().assign();
        let world = app.world_mut();
        world
            .spawn()
            .with(id)
            .with(Transform::default())
            .with(TimeScale(scale));
        (id.0, scale)
    });
    let plain = app.world().resource_mut::<SaveIds>().assign();
    app.world_mut()
        .spawn()
        .with(plain)
        .with(Transform::default());
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    // The effects end after the save.
    for (_, scale) in app.world().write::<TimeScale>().iter_mut() {
        scale.0 = 1.0;
    }
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    let scales = app.world().read::<TimeScale>();
    let scale_of = |id| scales.get(of_id(&app, id).expect("it came back")).copied();
    for (id, scale) in ids {
        assert_eq!(scale_of(id), Some(TimeScale(scale)));
    }
    assert_eq!(scale_of(plain.0), None);
    drop(scales);
    let _ = fs::remove_dir_all(&folder);
}

/// A [`game`] whose saves are written on `disk`, which has begun to play.
fn game_on(test: &str, disk: &Disk) -> (App, PathBuf) {
    let (mut app, folder) = game(test);
    saves(&app).write_on(disk.clone());
    play(&mut app);
    assert_eq!(heard(&app), []);
    (app, folder)
}

/// Puts the hero `at` a place, and sets their gold.
fn put_hero(app: &App, at: Vec2, gold: i32) {
    let world = app.world();
    let &[hero] = &heroes(app)[..] else {
        panic!("one hero");
    };
    let mut places = world.write::<Transform>();
    places.get_mut(hero).expect("a place").position = at;
    world.resource_mut::<Gold>().0 = gold;
}

/// Where the hero is, and their gold.
fn hero_now(app: &App) -> (Vec2, i32) {
    let world = app.world();
    let &[hero] = &heroes(app)[..] else {
        panic!("one hero");
    };
    let places = world.read::<Transform>();
    let at = places.get(hero).expect("a place").position;
    (at, world.resource::<Gold>().0)
}

/// What the game hears of the slot `slot` saved: in a tick, and in its
/// frame.
fn saved(slot: &str) -> [(&'static str, SaveEvent); 2] {
    ["tick", "frame"].map(|reader| {
        let slot = slot.to_string();
        (reader, SaveEvent::Saved { slot })
    })
}

#[test]
fn a_game_goes_on_while_its_save_is_written_and_hears_of_it_once_it_is() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("goes_on", &busy.disk());
    let path = folder.join("slot1.ksav");
    put_hero(&app, Vec2::new(30.0, 40.0), 7);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    // The world is saved as it was then, whatever the game does since.
    put_hero(&app, Vec2::new(99.0, 99.0), 1);
    for _ in 0..10 {
        app.update(TICK, &[]);
    }
    assert!(!folder.exists(), "the disk has not come to it");
    assert_eq!(heard(&app), [], "nothing is saved yet");
    // Its slot counts as saved, and no other.
    assert!(saves(&app).exists("slot1") && !saves(&app).exists("slot2"));

    // The first tick after the file is written hears of it, and its frame.
    let thread = busy.free();
    caught_up(&thread.disk());
    assert!(path.is_file());
    assert_eq!(heard(&app), []);
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"));
    app.update(TICK, &[]);
    assert_eq!(heard(&app), [], "once");

    // Read from its file, it is the world as it was when it was asked for.
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(hero_now(&app), (Vec2::new(30.0, 40.0), 7));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_frame_with_no_tick_keeps_what_was_written_for_the_next_tick() {
    let thread = DiskThread::start(None);
    let (mut app, folder) = game_on("no_tick", &thread.disk());
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    caught_up(&thread.disk());
    // A frame too short for a tick, as at a high frame rate.
    app.update(Duration::ZERO, &[]);
    assert_eq!(heard(&app), []);
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_slot_that_is_still_being_written_loads_from_memory() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("from_memory", &busy.disk());
    put_hero(&app, Vec2::new(30.0, 40.0), 7);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    put_hero(&app, Vec2::new(99.0, 99.0), 1);
    app.update(TICK, &[]);

    // Through its level, as any load.
    saves(&app).load("slot1");
    play(&mut app);
    assert!(!folder.exists(), "there is no file to read");
    assert_eq!(app.world().resource::<Entered>().0.len(), 2);
    assert_eq!(hero_now(&app), (Vec2::new(30.0, 40.0), 7));
    app.update(TICK, &[]);
    let loaded = SaveEvent::Loaded {
        slot: "slot1".to_string(),
        from_backup: None,
    };
    assert_eq!(heard(&app), [("tick", loaded.clone()), ("frame", loaded)]);

    // The write goes on, and is heard of.
    drop(busy.free());
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"));
    assert!(folder.join("slot1.ksav").is_file());
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_written_while_its_slot_loads_is_heard_of_before_the_load() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("while_it_loads", &busy.disk());
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    assert!(
        app.world()
            .resource::<StateMachine>()
            .is(StateKind::Loading)
    );
    // No tick runs while the level loads.
    drop(busy.free());
    play(&mut app);
    app.update(TICK, &[]);
    let loaded = SaveEvent::Loaded {
        slot: "slot1".to_string(),
        from_backup: None,
    };
    let [in_tick, in_frame] = saved("slot1");
    let expected = [
        in_tick,
        ("tick", loaded.clone()),
        in_frame,
        ("frame", loaded),
    ];
    assert_eq!(heard(&app), expected);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_later_save_of_a_slot_takes_the_place_of_one_that_is_not_written() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("later", &busy.disk());
    let places = [1.0, 2.0, 3.0].map(|x| Vec2::new(x, 40.0));
    for (at, gold) in places.into_iter().zip(1..) {
        put_hero(&app, at, gold);
        saves(&app).save("slot1");
        app.update(TICK, &[]);
    }
    assert_eq!(busy.waiting(), 1, "the last alone");
    // It is the one a load gets, from memory too.
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(hero_now(&app), (places[2], 3));
    app.update(TICK, &[]);
    heard(&app);

    drop(busy.free());
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"), "one event, for the last");
    // Only the last was written: it is no save's backup.
    let path = folder.join("slot1.ksav");
    assert!(path.is_file() && !backup_path(&path).exists());
    put_hero(&app, Vec2::ZERO, 0);
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(hero_now(&app), (places[2], 3));
    let _ = fs::remove_dir_all(&folder);
}

/// Opens `fifo` for reading in 10 seconds, unless what this returns is
/// dropped before: so that a game which writes into it, and not a thread,
/// fails its test, and does not wait for good.
fn open_unless_done(fifo: &Path) -> mpsc::Sender<()> {
    let (done, waits) = mpsc::channel();
    let fifo = fifo.to_path_buf();
    thread::spawn(move || {
        if waits.recv_timeout(Duration::from_secs(10)) == Err(mpsc::RecvTimeoutError::Timeout) {
            let _ = fs::read(fifo);
        }
    });
    done
}

#[test]
fn a_save_that_fails_after_a_later_one_was_asked_for_is_not_told() {
    // A FIFO where the first save's temporary file goes: the write waits
    // for a reader, as for a busy disk, and fails once it has one, as a
    // FIFO cannot be flushed.
    let thread = DiskThread::start(None);
    let (mut app, folder) = game_on("late_failure", &thread.disk());
    fs::create_dir_all(&folder).expect("the folder is made");
    let path = folder.join("slot1.ksav");
    let fifo = temp_path(&path);
    if !make_fifo(&fifo) {
        // Windows has none.
        let _ = fs::remove_dir_all(&folder);
        return;
    }
    let playing = open_unless_done(&fifo);
    put_hero(&app, Vec2::new(1.0, 40.0), 1);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    // So that the next one cannot take its place in the line.
    begun(&thread.disk());
    put_hero(&app, Vec2::new(2.0, 40.0), 2);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    assert_eq!(heard(&app), []);
    drop(playing);
    let read = fifo.clone();
    let first = within_a_while(&fifo, move || fs::read(read)).expect("it reads");
    assert!(first.starts_with(b"KSAV"), "the first save went into it");
    drop(thread);
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"));
    saves(&app).load("slot1");
    play(&mut app);
    assert_eq!(hero_now(&app), (Vec2::new(2.0, 40.0), 2));
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_that_the_disk_refuses_is_told_and_leaves_the_slot_as_it_was() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("refused", &busy.disk());
    // A folder where the temporary file goes.
    let path = folder.join("slot1.ksav");
    let temporary = temp_path(&path);
    fs::create_dir_all(&temporary).expect("the folder is made");
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    assert!(saves(&app).exists("slot1"), "until it fails");
    drop(busy.free());
    assert!(!saves(&app).exists("slot1"), "as soon as it has");
    app.update(TICK, &[]);
    let heard = heard(&app);
    let [
        (
            "tick",
            SaveEvent::SaveFailed {
                slot,
                reason: in_tick,
            },
        ),
        (
            "frame",
            SaveEvent::SaveFailed {
                reason: in_frame, ..
            },
        ),
    ] = &heard[..]
    else {
        panic!("one failure, in the tick and its frame: {heard:?}");
    };
    assert_eq!((slot.as_str(), in_tick), ("slot1", in_frame));
    let named = temporary.display().to_string();
    assert!(in_tick.contains(&named), "{in_tick}");
    // Nothing is left of it to load.
    saves(&app).load("slot1");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    assert!(
        matches!(
            &self::heard(&app)[..],
            [(_, SaveEvent::LoadFailed { missing: true, .. }), _]
        ),
        "the slot is empty"
    );
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_write_that_fails_leaves_the_slot_the_last_save_that_was_written() {
    let thread = DiskThread::start(None);
    // With no thread, a write has always ended by the time the engine looks at
    // it. With one it may have, on a fast disk.
    let disks = [
        ("keeps_the_last_alone", Disk::default()),
        ("keeps_the_last", thread.disk()),
    ];
    for (test, disk) in disks {
        let (mut app, folder) = game_on(test, &disk);
        put_hero(&app, Vec2::new(1.0, 40.0), 1);
        saves(&app).save("slot1");
        app.update(TICK, &[]);
        caught_up(&disk);
        // The game saves again before it hears of that one, in a frame with no
        // tick, and a folder is where the temporary file goes.
        let path = folder.join("slot1.ksav");
        fs::create_dir(temp_path(&path)).expect("the folder is made");
        put_hero(&app, Vec2::new(2.0, 40.0), 2);
        saves(&app).save("slot1");
        app.update(Duration::ZERO, &[]);
        caught_up(&disk);
        app.update(TICK, &[]);
        let heard = heard(&app);
        assert!(
            matches!(
                &heard[..],
                [
                    ("tick", SaveEvent::SaveFailed { .. }),
                    ("frame", SaveEvent::SaveFailed { .. })
                ]
            ),
            "{test}: one event for both, the later one's: {heard:?}"
        );
        saves(&app).load("slot1");
        play(&mut app);
        assert_eq!(hero_now(&app), (Vec2::new(1.0, 40.0), 1), "{test}");
        let _ = fs::remove_dir_all(&folder);
    }
}

#[test]
fn a_later_save_takes_the_place_of_one_written_before_another_was_refused() {
    let (mut app, folder) = game_on("refused_between", &Disk::default());
    // All before the next tick. No slot can have the third one's name.
    let asked = [
        ("slot1", TICK),
        ("slot2", Duration::ZERO),
        ("no slot", Duration::ZERO),
        ("slot1", Duration::ZERO),
    ];
    for (slot, elapsed) in asked {
        saves(&app).save(slot);
        app.update(elapsed, &[]);
    }
    assert_eq!(heard(&app), []);
    app.update(TICK, &[]);
    let heard = heard(&app);
    let heard_in = |reader: &str| -> Vec<(bool, &str)> {
        let events = heard.iter().filter(|(heard_in, _)| *heard_in == reader);
        events
            .map(|(_, event)| match event {
                SaveEvent::Saved { slot } => (true, slot.as_str()),
                SaveEvent::SaveFailed { slot, .. } => (false, slot.as_str()),
                other => panic!("no load was asked for: {other:?}"),
            })
            .collect()
    };
    let expected = [(true, "slot2"), (false, "no slot"), (true, "slot1")];
    assert_eq!(heard_in("tick"), expected);
    assert_eq!(heard_in("frame"), expected);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_refused_at_once_is_heard_of_after_the_one_before_it() {
    let thread = DiskThread::start(None);
    let (mut app, folder) = game_on("refused_at_once", &thread.disk());
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    caught_up(&thread.disk());
    // A saved child of an entity that is not saved: no save can hold it, so
    // the disk is given none.
    let unsaved = app.world_mut().spawn().id();
    let id = app.world().resource_mut::<SaveIds>().assign();
    app.world_mut().spawn().with(id).with(Parent {
        entity: unsaved,
        offset: Vec2::ZERO,
        rotation: 0.0,
    });
    saves(&app).save("slot1");
    app.update(Duration::ZERO, &[]);
    app.update(TICK, &[]);
    let heard = heard(&app);
    let [first, ("tick", refused), next, ("frame", again)] = &heard[..] else {
        panic!("two events, in the tick and its frame: {heard:?}");
    };
    assert_eq!([first.clone(), next.clone()], saved("slot1"));
    assert_eq!(refused, again);
    let SaveEvent::SaveFailed { slot, reason } = refused else {
        panic!("the second is refused: {refused:?}");
    };
    assert_eq!(slot, "slot1");
    assert!(reason.contains("has a `Parent`"), "{reason}");
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn a_save_is_not_undone_by_the_run_before_it_that_still_writes() {
    // The player saves and closes the game while the disk is busy, starts it
    // again, and saves again.
    let folder = std::env::temp_dir().join(format!("nadir-saves-runs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let lock = folder.join(LOCK_FILE);
    let last = BusyDisk::start_in(Some(&lock));
    let (mut closed, slots) = game_on("closed", &last.disk());
    put_hero(&closed, Vec2::new(1.0, 40.0), 1);
    saves(&closed).save("slot1");
    closed.update(TICK, &[]);
    drop(closed);

    let thread = DiskThread::start(Some(lock.clone()));
    let (mut app, _) = game_on("started_again", &thread.disk());
    saves(&app).set_folder(&slots);
    put_hero(&app, Vec2::new(2.0, 40.0), 2);
    saves(&app).save("slot1");
    app.update(TICK, &[]);
    waits_its_turn(&lock);
    app.update(TICK, &[]);
    assert_eq!(heard(&app), [], "the other run writes first");
    drop(last.free());
    caught_up(&thread.disk());
    app.update(TICK, &[]);
    assert_eq!(heard(&app), saved("slot1"));

    // Its save is the slot's, and the other run's is the one before it.
    let load = |app: &mut App| {
        put_hero(app, Vec2::ZERO, 0);
        saves(app).load("slot1");
        play(app);
        hero_now(app)
    };
    assert_eq!(load(&mut app), (Vec2::new(2.0, 40.0), 2));
    let path = slots.join("slot1.ksav");
    fs::rename(backup_path(&path), &path).expect("the save before");
    assert_eq!(load(&mut app), (Vec2::new(1.0, 40.0), 1));
    let _ = fs::remove_dir_all(&slots);
    let _ = fs::remove_dir_all(&folder);
}

#[test]
fn sixteen_slots_may_wait_for_the_disk_and_a_seventeenth_may_not() {
    let busy = BusyDisk::start();
    let (mut app, folder) = game_on("sixteen", &busy.disk());
    let slots: Vec<String> = (1..=16).map(|n| format!("slot{n}")).collect();
    for slot in &slots {
        saves(&app).save(slot);
        app.update(TICK, &[]);
    }
    app.update(TICK, &[]);
    assert_eq!(heard(&app), [], "they all wait");
    saves(&app).save("slot17");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    let failed = SaveEvent::SaveFailed {
        slot: "slot17".to_string(),
        reason: "the saves of 16 slots wait for the disk".to_string(),
    };
    assert_eq!(heard(&app), [("tick", failed.clone()), ("frame", failed)]);
    // One of a slot that waits takes no more room.
    saves(&app).save("slot3");
    app.update(TICK, &[]);
    app.update(TICK, &[]);
    assert_eq!(heard(&app), []);

    let thread = busy.free();
    caught_up(&thread.disk());
    // There is room again as soon as they are written, before the game has
    // heard of any.
    saves(&app).save("slot17");
    app.update(Duration::ZERO, &[]);
    caught_up(&thread.disk());
    app.update(TICK, &[]);
    let told: Vec<String> = heard(&app)
        .into_iter()
        .filter_map(|event| match event {
            ("tick", SaveEvent::Saved { slot }) => Some(slot),
            _ => None,
        })
        .collect();
    // In the order they were asked for, the last time each was.
    let mut every = slots;
    let again = every.remove(2);
    every.extend([again, "slot17".to_string()]);
    assert_eq!(told, every);
    let _ = fs::remove_dir_all(&folder);
}
