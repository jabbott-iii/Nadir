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

//! The timers of an app: the order they fire in, the tick a wait ends in
//! from each stage, cancels, a repeating timer's grid of due ticks, the
//! timers of despawned entities and of stopped groups, pauses, saves and
//! loads, and what a save's timers may hold.

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use nadir_codec::{Limits, json};
use nadir_core::Vec2;
use nadir_core::time::Frame;
use nadir_ecs::{FixedStage, FrameStage, ResMut};
use nadir_scene::{GameState, SaveId, SaveIdMap, SaveIds, StateKind, StateMachine, read_file};

use super::*;
use crate::{App, Config, Group, Groups, Parent, Player, Saves, Transform, reflect_context};

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

nadir_scene::reflect_struct! {
    /// A test's timer: its number, and the entity it is for, if any.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Job {
        id: u32,
        ship: Option<Entity>,
    }
}

impl TimerKey for Job {
    fn entity(&self) -> Option<Entity> {
        self.ship
    }
}

/// The timer `id` of no entity.
fn job(id: u32) -> Job {
    Job { id, ship: None }
}

/// The timer `id` of the entity `ship`.
fn ship_job(id: u32, ship: Entity) -> Job {
    Job {
        id,
        ship: Some(ship),
    }
}

/// What the game's systems heard fire: the tick each was due at and its
/// key's number, in the tick, then in the frame.
#[derive(Default)]
struct Heard {
    tick: Vec<(u64, u32)>,
    frame: Vec<(u64, u32)>,
}

/// Hears the tick's timers, after `nadir::timers` in `Gameplay`: each was
/// due in this tick.
fn hear(world: &World, _tick: &Tick) {
    let events = world.resource::<Events<TimerFired<Job>>>();
    let now = world.resource::<Timers>().tick();
    let mut heard = world.resource_mut::<Heard>();
    for fired in events.tick_events() {
        assert_eq!(fired.tick, now, "{fired:?} fired late");
        heard.tick.push((fired.tick, fired.key.id));
    }
}

/// Hears the timers of the frame's ticks.
fn hear_frame(world: &World, _frame: &Frame) {
    let events = world.resource::<Events<TimerFired<Job>>>();
    let mut heard = world.resource_mut::<Heard>();
    for fired in events.frame_events() {
        heard.frame.push((fired.tick, fired.key.id));
    }
}

/// An app with the key type [`Job`], whose systems hear its timers.
fn app() -> App {
    App::new(Config::default())
        .add_timers::<Job>()
        .insert_resource(Heard::default())
        .add_fixed_system(FixedStage::Gameplay, "hear", hear)
        .add_frame_system(FrameStage::Ui, "hear_frame", hear_frame)
}

/// Runs `ticks` frames of one tick.
fn run(app: &mut App, ticks: usize) {
    for _ in 0..ticks {
        app.update(TICK, &[]);
    }
}

/// The app's timers.
fn timers(app: &App) -> ResMut<'_, Timers> {
    app.world().resource_mut::<Timers>()
}

/// What the game's tick systems heard since this was last asked; the frame
/// systems heard the same.
fn heard(app: &App) -> Vec<(u64, u32)> {
    let mut heard = app.world().resource_mut::<Heard>();
    let tick = std::mem::take(&mut heard.tick);
    let frame = std::mem::take(&mut heard.frame);
    assert_eq!(tick, frame, "the frames heard what the ticks heard");
    tick
}

#[test]
fn timers_fire_by_due_tick_then_by_the_order_they_were_scheduled() {
    let mut app = app();
    {
        let mut timers = timers(&app);
        assert_eq!(timers.tick(), 0);
        assert!(timers.is_empty());
        assert_eq!(timers.schedule_in(3, job(1)), 3);
        assert_eq!(timers.schedule_in(1, job(2)), 1);
        assert_eq!(timers.schedule_every(2, job(3)), 2);
        assert_eq!(timers.schedule_in(3, job(4)), 3);
        assert_eq!(timers.schedule_in(2, job(5)), 2);
        assert_eq!(timers.len(), 5);
    }
    run(&mut app, 6);
    assert_eq!(
        heard(&app),
        [(1, 2), (2, 3), (2, 5), (3, 1), (3, 4), (4, 3), (6, 3)]
    );
    let timers = timers(&app);
    assert_eq!(timers.tick(), 6);
    assert_eq!(timers.len(), 1, "the repeating timer waits");
}

#[test]
fn a_wait_ends_that_many_ticks_after_the_tick_that_scheduled_it_from_any_stage() {
    /// Schedules `job(id)` in 2 ticks while the clock reads 1.
    fn in_tick_1(world: &World, id: u32) {
        let mut timers = world.resource_mut::<Timers>();
        if timers.tick() == 1 {
            assert_eq!(timers.schedule_in(2, job(id)), 3);
        }
    }
    let mut app = app()
        .add_fixed_system(FixedStage::Input, "input", |world, _| in_tick_1(world, 10))
        .add_fixed_system(FixedStage::Gameplay, "gameplay", |world, _| {
            in_tick_1(world, 11);
        })
        .add_fixed_system(FixedStage::Cleanup, "cleanup", |world, _| {
            in_tick_1(world, 12);
            // A wait of 0 counts as 1.
            let mut timers = world.resource_mut::<Timers>();
            if timers.tick() == 1 {
                assert_eq!(timers.schedule_in(0, job(13)), 2);
                assert_eq!(timers.schedule_every(0, job(14)), 2);
            }
        })
        .add_frame_system(FrameStage::Ui, "frame", |world, _| in_tick_1(world, 15));
    // Before the first tick, the clock reads 0.
    assert_eq!(timers(&app).schedule_in(1, job(16)), 1);
    run(&mut app, 4);
    assert_eq!(
        heard(&app),
        [
            (1, 16),
            (2, 13),
            (2, 14),
            (3, 10),
            (3, 11),
            (3, 12),
            (3, 14),
            (3, 15),
            (4, 14),
        ]
    );
}

#[test]
fn a_cancel_holds_for_every_timer_of_its_key_and_no_other() {
    let mut app = app().add_fixed_system(FixedStage::Gameplay, "stop", |world, _| {
        // A repeating timer stopped as it first fires.
        let fired = world.resource::<Events<TimerFired<Job>>>();
        if fired.tick_events().iter().any(|fired| fired.key.id == 7) {
            assert_eq!(world.resource_mut::<Timers>().cancel(&job(7)), 1);
        }
    });
    let (ship, other) = {
        let world = app.world_mut();
        (world.spawn().id(), world.spawn().id())
    };
    {
        let mut timers = timers(&app);
        timers.schedule_in(5, job(1));
        timers.schedule_in(9, job(1));
        timers.schedule_every(2, job(2));
        timers.schedule_in(5, job(3));
        timers.schedule_every(3, job(7));
        timers.schedule_in(6, ship_job(8, ship));
        timers.schedule_in(6, ship_job(8, other));
        assert_eq!(timers.cancel(&job(1)), 2);
        assert_eq!(timers.cancel(&job(1)), 0);
        assert_eq!(timers.cancel(&job(4)), 0, "no timer has the key");
        assert_eq!(timers.cancel(&ship_job(8, ship)), 1);
        assert_eq!(timers.len(), 4);
    }
    run(&mut app, 4);
    assert_eq!(timers(&app).cancel(&job(2)), 1);
    run(&mut app, 8);
    assert_eq!(heard(&app), [(2, 2), (3, 7), (4, 2), (5, 3), (6, 8)]);
    assert!(timers(&app).is_empty());
}

#[test]
fn a_repeating_timer_comes_due_on_its_grid_for_a_million_periods() {
    const START: u64 = 5;
    const PERIOD: u64 = 7;
    const PERIODS: u64 = 1_000_000;
    let mut app = App::new(Config::default()).add_timers::<Job>();
    let tick = Tick {
        index: 0,
        dt: 1.0 / 60.0,
    };
    let world = app.world_mut();
    world.resource_mut::<Timers>().tick = START;
    assert_eq!(
        world
            .resource_mut::<Timers>()
            .schedule_every(PERIOD, job(1)),
        START + PERIOD
    );
    // Run at the tick before each due tick, then at one 0 to 6 ticks after
    // it, as a clock that jumped would: it fires once, for its due tick,
    // and is next due a period after that, not after the late tick.
    let mut fired = 0;
    for period in 1..=PERIODS {
        let due = START + period * PERIOD;
        world.resource_mut::<Timers>().tick = due - 1;
        fire(world, &tick);
        assert!(
            world
                .resource::<Events<TimerFired<Job>>>()
                .tick_events()
                .is_empty(),
            "fired before {due}"
        );
        world.resource_mut::<Timers>().tick = due + period % PERIOD;
        fire(world, &tick);
        let events = std::mem::take(&mut *world.resource_mut::<Events<TimerFired<Job>>>());
        assert_eq!(
            events.tick_events(),
            [TimerFired {
                key: job(1),
                tick: due
            }]
        );
        fired += 1;
    }
    assert_eq!(fired, PERIODS);
    let mut timers = world.resource_mut::<Timers>();
    let next = timers.queue::<Job>().heap.peek().map(|timer| timer.due);
    assert_eq!(next, Some(START + (PERIODS + 1) * PERIOD));
}

#[test]
fn a_repeating_timer_at_the_end_of_the_clock_is_dropped_rather_than_firing_again() {
    let period = NonZeroU64::new(10).expect("not 0");
    assert_eq!(next_due(20, period, 20), Some(30));
    assert_eq!(next_due(20, period, 29), Some(30));
    assert_eq!(next_due(20, period, 30), Some(40));
    assert_eq!(
        next_due(u64::MAX - 10, period, u64::MAX - 10),
        Some(u64::MAX)
    );
    assert_eq!(next_due(u64::MAX - 9, period, u64::MAX - 9), None);
    assert_eq!(next_due(0, NonZeroU64::MIN, u64::MAX), None);

    let mut app = app();
    {
        let mut timers = timers(&app);
        timers.tick = u64::MAX - 1;
        timers.schedule_every(1, job(1));
        timers.schedule_in(5, job(2));
    }
    run(&mut app, 3);
    // Due at the clock's last tick, it fires there once; the other is due
    // there too, as a wait past the end ends at it.
    assert_eq!(heard(&app), [(u64::MAX, 1), (u64::MAX, 2)]);
    assert_eq!(timers(&app).tick(), u64::MAX);
    assert!(timers(&app).is_empty());
}

#[test]
fn a_timer_for_a_despawned_entity_is_dropped_without_firing() {
    let mut app = app();
    let (ship, other) = {
        let world = app.world_mut();
        (world.spawn().id(), world.spawn().id())
    };
    {
        let mut timers = timers(&app);
        timers.schedule_in(5, ship_job(1, ship));
        timers.schedule_every(2, ship_job(2, ship));
        timers.schedule_in(5, ship_job(3, other));
        timers.schedule_in(6, job(4));
    }
    run(&mut app, 3);
    assert_eq!(heard(&app), [(2, 2)]);
    app.world_mut().despawn(ship);
    // A newer entity in the despawned one's slot is not the timers'.
    let newer = app.world_mut().spawn().id();
    assert_eq!(newer.index(), ship.index());
    assert_ne!(newer, ship);
    assert_eq!(timers(&app).len(), 4, "dropped only when due");
    run(&mut app, 2);
    assert_eq!(timers(&app).len(), 1);
    run(&mut app, 5);
    assert_eq!(heard(&app), [(5, 3), (6, 4)]);
    assert!(timers(&app).is_empty());
}

#[test]
fn the_timers_and_their_clock_stand_still_while_the_game_is_paused() {
    let mut app = app();
    timers(&app).schedule_in(2, job(1));
    timers(&app).schedule_every(1, job(2));
    run(&mut app, 1);
    let set = |app: &App, state| app.world().resource_mut::<StateMachine>().set(state);
    set(&app, GameState::Paused);
    run(&mut app, 5);
    assert!(app.world().resource::<StateMachine>().is(StateKind::Paused));
    assert_eq!(timers(&app).tick(), 1);
    set(&app, GameState::InGame);
    run(&mut app, 1);
    assert_eq!(timers(&app).tick(), 2);
    assert_eq!(heard(&app), [(1, 2), (2, 1), (2, 2)]);
}

/// The group of the ships of a battle.
const BATTLE: Group = Group(1);

/// Stops and starts groups: what runs in `app` from the next tick on.
fn stop_only(app: &App, groups: &[Group]) {
    let mut stopped = app.world().resource_mut::<Groups>();
    *stopped = Groups::default();
    for &group in groups {
        stopped.stop(group);
    }
}

#[test]
fn a_stopped_group_s_timers_wait_and_those_of_no_entity_run_on() {
    let mut app = app();
    let world = app.world_mut();
    let ship = world.spawn().with(BATTLE).id();
    let turret = Parent {
        entity: ship,
        offset: Vec2::ZERO,
        rotation: 0.0,
    };
    let turret = world.spawn().with(turret).id();
    let station = world.spawn().id();
    {
        let mut timers = timers(&app);
        timers.schedule_in(4, ship_job(1, ship));
        timers.schedule_every(3, ship_job(2, turret));
        timers.schedule_in(4, ship_job(3, station));
        timers.schedule_in(5, job(4));
    }
    run(&mut app, 2);
    stop_only(&app, &[BATTLE]);
    run(&mut app, 10);
    assert_eq!(heard(&app), [(4, 3), (5, 4)]);
    // Set while it waits, a timer has its whole wait to go once it runs.
    timers(&app).schedule_in(2, ship_job(5, ship));
    run(&mut app, 1);
    stop_only(&app, &[]);
    run(&mut app, 6);
    // Eleven ticks later than they would have come, and in the order that
    // they would have come in.
    assert_eq!(heard(&app), [(14, 2), (15, 1), (15, 5), (17, 2)]);
}

#[test]
fn the_timers_put_off_come_in_order_among_those_that_are_not() {
    let mut app = app();
    let world = app.world_mut();
    let ships = [(); 20].map(|()| world.spawn().with(BATTLE).id());
    let station = world.spawn().id();
    for (ticks, &ship) in (1..).zip(&ships) {
        let mut timers = timers(&app);
        timers.schedule_in(ticks * 2, ship_job(1, ship));
        timers.schedule_in(ticks * 2, ship_job(2, station));
    }
    stop_only(&app, &[BATTLE]);
    run(&mut app, 3);
    stop_only(&app, &[]);
    run(&mut app, 43);
    let mut expected: Vec<(u64, u32)> = (1..=20)
        .flat_map(|ticks| [(ticks * 2 + 3, 1), (ticks * 2, 2)])
        .collect();
    expected.sort_unstable();
    assert_eq!(heard(&app), expected);
}

#[test]
fn a_timer_put_off_goes_no_further_than_the_clock_s_end() {
    let mut app = app();
    let ship = app.world_mut().spawn().with(BATTLE).id();
    let due = timers(&app).schedule_in(u64::MAX, ship_job(1, ship));
    assert_eq!(due, u64::MAX);
    stop_only(&app, &[BATTLE]);
    run(&mut app, 3);
    assert_eq!((timers(&app).len(), heard(&app)), (1, vec![]));
}

#[test]
fn a_despawned_entity_s_timer_is_dropped_when_due_though_every_group_is_stopped() {
    let mut app = app();
    let world = app.world_mut();
    let ship = world.spawn().with(BATTLE).id();
    let wreck = world.spawn().with(BATTLE).id();
    timers(&app).schedule_in(3, ship_job(1, ship));
    timers(&app).schedule_every(3, ship_job(2, wreck));
    app.world_mut().despawn(wreck);
    stop_only(&app, &[Group::MAIN, BATTLE]);
    run(&mut app, 2);
    assert_eq!(timers(&app).len(), 2);
    run(&mut app, 2);
    assert_eq!((timers(&app).len(), heard(&app)), (1, vec![]));
}

/// A folder of its own for the test `test`, emptied.
fn folder_for(test: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("nadir-timers-{test}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    folder
}

/// The entity of save id `id`.
fn of_id(app: &App, id: SaveId) -> Option<Entity> {
    let ids = app.world().read::<SaveId>();
    ids.iter()
        .find(|&(_, &other)| other == id)
        .map(|(entity, _)| entity)
}

#[test]
fn a_save_and_load_in_the_middle_of_a_wait_fires_at_the_same_tick() {
    let folder = folder_for("save");
    let mut app = app();
    app.world().resource_mut::<Saves>().set_folder(&folder);
    let hero_id = app.world().resource_mut::<SaveIds>().assign();
    let (hero, drone) = {
        let world = app.world_mut();
        let hero = world
            .spawn()
            .with(hero_id)
            .with(Player)
            .with(Transform::at(Vec2::new(3.0, 4.0)))
            .id();
        // Not saved: the save leaves out its timer, as it does the drone.
        let drone = world.spawn().with(Transform::default()).id();
        (hero, drone)
    };
    {
        let mut timers = timers(&app);
        timers.schedule_in(100, ship_job(1, hero));
        timers.schedule_every(30, job(2));
        timers.schedule_in(100, ship_job(3, drone));
    }
    run(&mut app, 40);
    app.world().resource_mut::<Saves>().save("slot1");
    run(&mut app, 1);
    run(&mut app, 89);
    assert_eq!(timers(&app).tick(), 130);
    assert_eq!(
        heard(&app),
        [(30, 2), (60, 2), (90, 2), (100, 1), (100, 3), (120, 2)]
    );

    // What the save holds: the clock after tick 41, and the two timers it
    // keeps, by due tick, the hero by its save id.
    let save = read_file(&folder.join("slot1.ksav"), Limits::default()).expect("the save");
    let (_, saved) = save
        .data
        .globals
        .iter()
        .find(|(name, _)| name == "Timers")
        .expect("the timers are saved");
    let expected = json::parse(
        r#"{"tick": 41, "next_sequence": 3, "timers": {"Job": [
            {"due": 60, "sequence": 1, "every": 30, "key": {"id": 2, "ship": null}},
            {"due": 100, "sequence": 0, "key": {"id": 1, "ship": 1}}
        ]}}"#,
        Limits::default(),
    )
    .expect("the test's JSON");
    assert_eq!(saved, &expected);

    // A timer scheduled since the save is dropped by the load.
    timers(&app).schedule_in(5, job(4));
    app.world().resource_mut::<Saves>().load("slot1");
    run(&mut app, 1);
    assert_eq!(heard(&app), []);
    let new_hero = of_id(&app, hero_id).expect("the hero came back");
    assert!(!app.world().is_alive(hero));
    {
        let mut timers = timers(&app);
        assert_eq!(timers.tick(), 41);
        assert_eq!(timers.len(), 2);
        let keys: Vec<Job> = timers
            .queue::<Job>()
            .heap
            .iter()
            .map(|timer| timer.key)
            .collect();
        assert!(keys.contains(&ship_job(1, new_hero)), "{keys:?}");
    }
    run(&mut app, 89);
    assert_eq!(heard(&app), [(60, 2), (90, 2), (100, 1), (120, 2)]);
    // A timer scheduled after the load comes after those it read.
    let sequence = timers(&app).next_sequence;
    assert_eq!(sequence, 3);
    let _ = fs::remove_dir_all(&folder);
}

nadir_scene::reflect_enum! {
    /// A second key type.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    enum Dawn {
        #[default]
        Breaks,
    }
}

impl TimerKey for Dawn {}

#[test]
fn key_types_are_added_once_each_and_saved_side_by_side() {
    let app = App::new(Config::default());
    {
        let registry = app.world().resource::<TypeRegistry>();
        assert!(
            registry.resource("Timers").is_none(),
            "a game with no key type saves no timers"
        );
    }
    let app = app
        .add_timers::<Job>()
        .add_timers::<Dawn>()
        .add_timers::<Job>();
    assert!(
        app.world()
            .resource::<TypeRegistry>()
            .resource("Timers")
            .is_some()
    );
    let names: Vec<&str> = app
        .world()
        .resource::<TimerKeys>()
        .types
        .iter()
        .map(|key| key.name)
        .collect();
    assert_eq!(names, ["Job", "Dawn"]);
    let write = |app: &App| {
        reflect_context(app.world(), "test", |mut cx| {
            app.world().resource::<Timers>().to_value(&mut cx)
        })
    };
    let parse = |text: &str| json::parse(text, Limits::default()).expect("the test's JSON");
    assert_eq!(
        write(&app),
        parse(r#"{"tick": 0, "next_sequence": 0, "timers": {}}"#),
        "a key type with no timers is left out"
    );
    {
        let mut timers = timers(&app);
        assert_eq!(timers.queues.len(), 2);
        timers.schedule_in(4, Dawn::Breaks);
        // Scheduled soonest last, so that the heap holds them out of order.
        for id in (1..=5).rev() {
            timers.schedule_in(u64::from(id), job(id));
        }
        timers.schedule_every(2, job(6));
    }
    let expected = parse(
        r#"{"tick": 0, "next_sequence": 7, "timers": {
            "Job": [
                {"due": 1, "sequence": 5, "key": {"id": 1, "ship": null}},
                {"due": 2, "sequence": 4, "key": {"id": 2, "ship": null}},
                {"due": 2, "sequence": 6, "every": 2, "key": {"id": 6, "ship": null}},
                {"due": 3, "sequence": 3, "key": {"id": 3, "ship": null}},
                {"due": 4, "sequence": 2, "key": {"id": 4, "ship": null}},
                {"due": 5, "sequence": 1, "key": {"id": 5, "ship": null}}
            ],
            "Dawn": [{"due": 4, "sequence": 0, "key": "Breaks"}]
        }}"#,
    );
    assert_eq!(write(&app), expected, "by due tick, then by sequence");
}

mod other {
    use nadir_scene::reflect_newtype;

    use super::TimerKey;

    reflect_newtype! {
        /// Another key type named `Job`.
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        pub(super) struct Job(pub(super) u8);
    }

    impl TimerKey for Job {}
}

#[test]
#[should_panic(expected = "two timer key types are named `Job`: rename one of them")]
fn two_key_types_of_one_name_cannot_both_be_added() {
    let _ = App::new(Config::default())
        .add_timers::<Job>()
        .add_timers::<other::Job>();
}

#[test]
#[should_panic(
    expected = "the timer key type `Dawn` was not added: call `App::add_timers::<Dawn>()`"
)]
fn a_timer_of_a_key_type_not_added_is_refused() {
    let app = App::new(Config::default()).add_timers::<Job>();
    app.world()
        .resource_mut::<Timers>()
        .schedule_in(1, Dawn::Breaks);
}

/// The timers read from the JSON `text` in the context of `app`'s, with
/// save ids for none or `ids`.
fn read(app: &App, text: &str, ids: SaveIdMap) -> Result<Timers, ReflectError> {
    let value = json::parse(text, Limits::default()).expect("the test's JSON");
    reflect_context(app.world(), "slot.ksav", |cx| {
        Timers::from_value(&value, &mut cx.with_save_ids(ids))
    })
}

#[test]
fn a_save_s_timers_are_read_back_as_they_were_written() {
    let mut app = App::new(Config::default())
        .add_timers::<Dawn>()
        .add_timers::<Job>();
    let ship = app.world_mut().spawn().with(SaveId(7)).id();
    let mut ids = SaveIdMap::new();
    ids.insert(ship, 7);
    let text = r#"{"tick": 40, "next_sequence": 9, "timers": {
        "Job": [
            {"due": 41, "sequence": 3, "key": {"id": 5, "ship": 7}},
            {"due": 41, "sequence": 2, "every": 4, "key": {"id": 6, "ship": null}}
        ],
        "Dawn": [{"due": 50, "sequence": 8, "key": "Breaks"}]
    }}"#;
    let mut loaded = read(&app, text, ids.clone()).expect("timers");
    assert_eq!(loaded.tick(), 40);
    assert_eq!(loaded.next_sequence, 9);
    assert_eq!(loaded.len(), 3);
    let written = reflect_context(app.world(), "slot.ksav", |cx| {
        loaded.to_value(&mut cx.with_save_ids(ids))
    });
    let expected = json::parse(
        r#"{"tick": 40, "next_sequence": 9, "timers": {
            "Dawn": [{"due": 50, "sequence": 8, "key": "Breaks"}],
            "Job": [
                {"due": 41, "sequence": 2, "every": 4, "key": {"id": 6, "ship": null}},
                {"due": 41, "sequence": 3, "key": {"id": 5, "ship": 7}}
            ]
        }}"#,
        Limits::default(),
    )
    .expect("the test's JSON");
    assert_eq!(written, expected, "by the order the game added the types");
    let next = loaded.queue::<Job>().heap.peek().map(|timer| timer.key);
    assert_eq!(next, Some(job(6)), "by due tick, then by sequence");
    let keys: Vec<Job> = loaded.queue::<Job>().heap.iter().map(|t| t.key).collect();
    assert!(keys.contains(&ship_job(5, ship)), "{keys:?}");
}

#[test]
fn the_next_sequence_read_comes_after_every_timer_read() {
    let app = App::new(Config::default()).add_timers::<Job>();
    let text = r#"{"tick": 3, "timers": {"Job": [
        {"due": 9, "sequence": 41, "key": {"id": 1}},
        {"due": 8, "sequence": 12, "key": {"id": 2}}
    ]}, "later": true}"#;
    let mut timers = read(&app, text, SaveIdMap::new()).expect("timers");
    assert_eq!(timers.next_sequence, 42);
    // The member it does not know is a warning, not an error, and so is
    // one of a timer's below.
    assert_eq!(timers.schedule_in(6, job(3)), 9);
    let order: Vec<u32> = {
        let heap = &mut timers.queue::<Job>().heap;
        std::iter::from_fn(|| heap.pop().map(|timer| timer.key.id)).collect()
    };
    assert_eq!(order, [2, 1, 3]);
    let text = r#"{"timers": {"Job": [{"due": 1, "sequence": 0, "key": {"id": 1}, "x": 0}]}}"#;
    let timers = read(&app, text, SaveIdMap::new()).expect("timers");
    assert_eq!(
        (timers.tick(), timers.next_sequence, timers.len()),
        (0, 1, 1)
    );
}

#[test]
fn a_save_s_timers_that_do_not_fit_are_refused_and_say_where() {
    let app = App::new(Config::default()).add_timers::<Job>();
    let error = |text: &str| {
        let error = read(&app, text, SaveIdMap::new()).expect_err("refused");
        (error.path, error.kind)
    };
    assert_eq!(
        error(r#"[1, 2]"#),
        (
            String::new(),
            ReflectErrorKind::Expected {
                expected: "an object",
                found: "an array"
            }
        )
    );
    assert_eq!(
        error(r#"{"timers": {"Dusk": []}}"#),
        (
            "timers".to_string(),
            ReflectErrorKind::UnknownName {
                what: "timer key type the game added",
                name: "Dusk".to_string()
            }
        )
    );
    assert_eq!(
        error(r#"{"timers": {"Job": {}}}"#),
        (
            "timers.Job".to_string(),
            ReflectErrorKind::Expected {
                expected: "an array of timers",
                found: "an object"
            }
        )
    );
    assert_eq!(
        error(r#"{"timers": {"Job": [{"due": 1, "sequence": 0, "every": 0, "key": {}}]}}"#),
        (
            "timers.Job[0].every".to_string(),
            ReflectErrorKind::OutOfRange {
                type_name: "NonZeroU64",
                value: "0".to_string()
            }
        )
    );
    for missing in ["due", "sequence", "key"] {
        let members: Vec<String> = [r#""due": 1"#, r#""sequence": 0"#, r#""key": {}"#]
            .iter()
            .filter(|member| !member.contains(missing))
            .map(|member| member.to_string())
            .collect();
        let text = format!(r#"{{"timers": {{"Job": [{{{}}}]}}}}"#, members.join(", "));
        assert_eq!(
            error(&text),
            (
                "timers.Job[0]".to_string(),
                ReflectErrorKind::MissingField { field: missing }
            ),
            "{text}"
        );
    }
    assert_eq!(
        error(r#"{"tick": -1}"#).0,
        "tick",
        "a clock before 0 does not fit"
    );
    assert_eq!(
        error(r#"{"timers": {"Job": [{"due": 1, "sequence": 0, "key": {"ship": 9}}]}}"#),
        (
            "timers.Job[0].key.ship".to_string(),
            ReflectErrorKind::UnknownEntity { id: 9 }
        )
    );

    // A reader without the game's key types cannot make their lists.
    let value = json::parse(r#"{"tick": 1}"#, Limits::default()).expect("the test's JSON");
    let error =
        Timers::from_value(&value, &mut ReflectContext::new("slot.ksav")).expect_err("refused");
    assert_eq!(
        error.kind,
        ReflectErrorKind::NoContext {
            needs: "the game's timer key types, to read timers"
        }
    );
}

/// A frame of 15 ticks of 2,000 timers, a thousand of them scheduled again
/// as they fire, allocates nothing once the timers and their events have
/// grown to the most they hold. Every period and wait divides 15, so each
/// frame fires as many as the last.
#[cfg(feature = "dev")]
#[test]
fn a_frame_of_ticks_of_many_timers_allocates_nothing() {
    use crate::TickStats;

    const PERIODS: [u64; 4] = [1, 3, 5, 15];
    /// How many timers fired.
    struct Fired(usize);
    fn again(world: &World, _tick: &Tick) {
        let fired = world.resource::<Events<TimerFired<Job>>>();
        world.resource_mut::<Fired>().0 += fired.tick_events().len();
        let mut timers = world.resource_mut::<Timers>();
        for fired in fired.tick_events() {
            if fired.key.id >= 1000 {
                timers.schedule_in(PERIODS[fired.key.id as usize % 4], fired.key);
            }
        }
    }
    let mut app = App::new(Config::default())
        .add_timers::<Job>()
        .insert_resource(Fired(0))
        .add_fixed_system(FixedStage::Gameplay, "again", again);
    let ships: Vec<Entity> = (0..10).map(|_| app.world_mut().spawn().id()).collect();
    {
        let mut timers = timers(&app);
        for id in 0..2000u32 {
            let period = PERIODS[id as usize % 4];
            let key = match id % 2 {
                0 => job(id),
                _ => ship_job(id, ships[id as usize % 10]),
            };
            if id < 1000 {
                timers.schedule_every(period, key);
            } else {
                timers.schedule_in(period, key);
            }
        }
    }
    for _ in 0..3 {
        app.update(Duration::from_secs(1), &[]);
    }
    app.world().resource_mut::<Fired>().0 = 0;
    let start = nadir_platform::thread_alloc_counts();
    app.update(Duration::from_secs(1), &[]);
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(app.world().resource::<TickStats>().ticks, 15);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
    // In 15 ticks, each of the 500 timers of period 1 fires 15 times, of 3
    // five times, of 5 three times, and of 15 once.
    assert_eq!(app.world().resource::<Fired>().0, 500 * (15 + 5 + 3 + 1));
    assert_eq!(timers(&app).len(), 2000);
    assert_eq!(timers(&app).tick(), 60);
}
