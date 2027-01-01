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

//! An app's stats: the tick a modifier expires at, with pauses, stopped
//! groups, despawned entities and modifiers removed early; saves and loads;
//! what a save, a prefab or a level may write; and a steady tick that
//! allocates nothing.

use std::fs;
use std::time::Duration;

use nadir_codec::{Limits, json};
use nadir_core::Vec2;
use nadir_ecs::{Access, FixedStage, ResMut};
use nadir_scene::{GameState, SaveId, SaveIds, StateMachine, read_file};
use nadir_stats::{Caps, GroupId, Stacking, Step};

use super::*;
use crate::{
    App, Config, Group, Groups, Player, Saves, ScheduleMode, Transform, Workers, reflect_context,
};

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

const BOOST: SourceId = SourceId(1);
const ARMOR: SourceId = SourceId(2);

/// The ids of the test's stats: a resource.
#[derive(Clone, Copy)]
struct Ids {
    speed: StatId,
    hull: StatId,
    aura: GroupId,
    burning: Tags,
    docked: Tags,
}

fn defs() -> (StatDefs, Ids) {
    let mut defs = StatDefs::new();
    let ids = Ids {
        speed: defs.stat("speed", Caps::at_least(0.0)),
        hull: defs.stat("hull", Caps::NONE),
        aura: defs.group("aura", Step::Percent, Stacking::Highest),
        burning: defs.tag("burning"),
        docked: defs.tag("docked"),
    };
    (defs, ids)
}

/// An app with the test's stats.
fn app() -> (App, Ids) {
    let (defs, ids) = defs();
    (App::new(Config::default()).add_stats(defs), ids)
}

/// Spawns an entity with a speed of 100.
fn ship(app: &mut App, ids: Ids) -> Entity {
    let mut stats = Stats::new(&app.world().resource());
    stats.0.set_base(ids.speed, 100.0);
    app.world_mut().spawn().with(stats).id()
}

fn timers(app: &App) -> ResMut<'_, Timers> {
    app.world().resource_mut::<Timers>()
}

/// Changes the stats of `entity`, with the app's timers.
fn change<R>(app: &App, entity: Entity, with: impl FnOnce(&mut Stats, &mut Timers) -> R) -> R {
    let mut stats = app.world().write::<Stats>();
    let stats = stats.get_mut(entity).expect("it has stats");
    with(stats, &mut timers(app))
}

/// Adds 50 percent of speed to `entity` for `ticks` ticks.
fn boost(app: &App, entity: Entity, ids: Ids, ticks: u64) -> ModifierId {
    let modifier = Modifier::new(ids.speed, Op::Percent, 50.0, BOOST);
    change(app, entity, |stats, timers| {
        stats.add_for(ticks, modifier, entity, timers)
    })
}

fn speed(app: &App, entity: Entity, ids: Ids) -> f32 {
    let stats = app.world().read::<Stats>();
    stats.get(entity).expect("it has stats").value(ids.speed)
}

/// The speed after each of `ticks` ticks.
fn run(app: &mut App, entity: Entity, ids: Ids, ticks: usize) -> Vec<f32> {
    let mut speeds = Vec::new();
    for _ in 0..ticks {
        app.update(TICK, &[]);
        speeds.push(speed(app, entity, ids));
    }
    speeds
}

/// What the systems of each stage saw: the timers' tick and the speed.
#[derive(Default)]
struct Seen {
    input: Vec<(u64, f32)>,
    gameplay: Vec<(u64, f32)>,
}

#[test]
fn a_modifier_added_for_some_ticks_is_gone_at_its_tick_from_gameplay_on() {
    fn now(world: &World) -> (u64, f32) {
        let ids = *world.resource::<Ids>();
        let stats = world.read::<Stats>();
        let (_, stats) = stats.iter().next().expect("the ship");
        (world.resource::<Timers>().tick(), stats.value(ids.speed))
    }
    let (app, ids) = app();
    let mut app = app
        .insert_resource(ids)
        .insert_resource(Seen::default())
        .add_fixed_system(FixedStage::Input, "input", |world, _| {
            world.resource_mut::<Seen>().input.push(now(world));
        })
        .add_fixed_system(FixedStage::Gameplay, "gameplay", |world, _| {
            world.resource_mut::<Seen>().gameplay.push(now(world));
        });
    let ship = ship(&mut app, ids);
    boost(&app, ship, ids, 3);
    let applied = change(&app, ship, |stats, _| stats.0.modifiers()[0]);
    assert_eq!((applied.id.number(), applied.until), (0, Some(3)));
    assert_eq!(speed(&app, ship, ids), 150.0);
    run(&mut app, ship, ids, 4);
    let seen = app.world().resource::<Seen>();
    // It counts for three ticks' `Input`, the last of them the tick it goes
    // in, and is gone when that tick's `Gameplay` starts.
    assert_eq!(seen.input, [(1, 150.0), (2, 150.0), (3, 150.0), (4, 100.0)]);
    assert_eq!(
        seen.gameplay,
        [(1, 150.0), (2, 150.0), (3, 100.0), (4, 100.0)]
    );
    assert!(app.world().resource::<Timers>().is_empty());
}

#[test]
fn a_wait_of_no_ticks_is_one() {
    let (mut app, ids) = app();
    let ship = ship(&mut app, ids);
    boost(&app, ship, ids, 0);
    assert_eq!(speed(&app, ship, ids), 150.0);
    assert_eq!(run(&mut app, ship, ids, 1), [100.0]);
}

#[test]
fn each_modifier_goes_at_its_own_tick_and_one_without_a_time_stays() {
    let (mut app, ids) = app();
    let one = ship(&mut app, ids);
    let other = ship(&mut app, ids);
    boost(&app, one, ids, 2);
    boost(&app, one, ids, 4);
    boost(&app, one, ids, 4);
    boost(&app, other, ids, 3);
    let flat = Modifier::new(ids.speed, Op::Flat, 10.0, ARMOR);
    change(&app, one, |stats, _| stats.0.add(flat));
    assert_eq!(speed(&app, one, ids), 275.0);
    let mut speeds = Vec::new();
    for _ in 0..5 {
        app.update(TICK, &[]);
        speeds.push((speed(&app, one, ids), speed(&app, other, ids)));
    }
    assert_eq!(
        speeds,
        [
            (275.0, 150.0),
            (220.0, 150.0),
            (220.0, 100.0),
            (110.0, 100.0),
            (110.0, 100.0)
        ]
    );
}

#[test]
fn a_modifier_removed_early_leaves_a_timer_that_changes_nothing() {
    let (mut app, ids) = app();
    let ship = ship(&mut app, ids);
    let short = boost(&app, ship, ids, 2);
    change(&app, ship, |stats, _| stats.0.remove(short)).expect("it was there");
    // The same boost again, for longer: the first one's timer spares it.
    boost(&app, ship, ids, 4);
    assert_eq!(timers(&app).len(), 2);
    assert_eq!(run(&mut app, ship, ids, 4), [150.0, 150.0, 150.0, 100.0]);
    assert!(timers(&app).is_empty());
}

#[test]
fn a_modifier_s_time_stands_still_while_the_game_is_paused() {
    let (mut app, ids) = app();
    let ship = ship(&mut app, ids);
    boost(&app, ship, ids, 2);
    assert_eq!(run(&mut app, ship, ids, 1), [150.0]);
    let set = |app: &App, state| app.world().resource_mut::<StateMachine>().set(state);
    set(&app, GameState::Paused);
    assert_eq!(run(&mut app, ship, ids, 5), [150.0; 5]);
    set(&app, GameState::InGame);
    assert_eq!(run(&mut app, ship, ids, 1), [100.0]);
}

#[test]
fn a_modifier_s_time_stands_still_while_its_entity_s_group_is_stopped() {
    let (mut app, ids) = app();
    let fighter = ship(&mut app, ids);
    let station = ship(&mut app, ids);
    app.world_mut().write::<Group>().insert(fighter, Group(1));
    boost(&app, fighter, ids, 3);
    boost(&app, station, ids, 3);
    assert_eq!(run(&mut app, fighter, ids, 1), [150.0]);
    let groups = |app: &App, set: fn(&mut Groups, Group)| {
        set(&mut app.world().resource_mut::<Groups>(), Group(1));
    };
    groups(&app, Groups::stop);
    assert_eq!(
        run(&mut app, station, ids, 5),
        [150.0, 100.0, 100.0, 100.0, 100.0]
    );
    // One added as it waits has its whole time.
    boost(&app, fighter, ids, 4);
    assert_eq!(run(&mut app, fighter, ids, 5), [200.0; 5]);
    // A modifier's own end is put off with the timer that ends it.
    let ends: Vec<Option<u64>> = {
        let stats = app.world().read::<Stats>();
        let modifiers = stats.get(fighter).expect("it has stats").0.modifiers();
        modifiers.iter().map(|applied| applied.until).collect()
    };
    assert_eq!(timers(&app).tick(), 11);
    assert_eq!(ends, [Some(13), Some(15)]);
    groups(&app, Groups::start);
    assert_eq!(
        run(&mut app, fighter, ids, 5),
        [200.0, 150.0, 150.0, 100.0, 100.0]
    );
    assert!(timers(&app).is_empty());
}

#[test]
fn a_modifier_expires_at_the_same_tick_under_the_parallel_schedule() {
    /// The speed that a system declared to read stats sees, tick by tick.
    fn watch(world: &World, _: &Tick) {
        let ids = *world.resource::<Ids>();
        let stats = world.read::<Stats>();
        let (_, stats) = stats.iter().next().expect("the ship");
        world
            .resource_mut::<Vec<f32>>()
            .push(stats.value(ids.speed));
    }
    let seen = |schedule| {
        let (defs, ids) = defs();
        let mut app = App::new(Config {
            threads: Workers::Count(2),
            schedule,
            ..Config::default()
        })
        .add_stats(defs)
        .insert_resource(ids)
        .insert_resource(Vec::<f32>::new())
        .add_fixed_system_with(
            FixedStage::Gameplay,
            "watch",
            watch,
            Access::new()
                .reads::<Stats>()
                .reads_resource::<Ids>()
                .writes_resource::<Vec<f32>>(),
        );
        let ship = ship(&mut app, ids);
        boost(&app, ship, ids, 3);
        run(&mut app, ship, ids, 5);
        app.world().resource::<Vec<f32>>().clone()
    };
    assert_eq!(
        seen(ScheduleMode::Serial),
        [150.0, 150.0, 100.0, 100.0, 100.0]
    );
    assert_eq!(seen(ScheduleMode::Parallel), seen(ScheduleMode::Serial));
}

#[test]
fn an_entity_gone_or_without_its_stats_does_not_stop_the_others() {
    let (mut app, ids) = app();
    let gone = ship(&mut app, ids);
    let bare = ship(&mut app, ids);
    let last = ship(&mut app, ids);
    for entity in [gone, bare, last] {
        boost(&app, entity, ids, 1);
    }
    let mut commands = app.world_mut().commands();
    commands.despawn(gone);
    commands.remove::<Stats>(bare);
    app.world_mut().apply_commands();
    assert_eq!(run(&mut app, last, ids, 1), [100.0]);
    assert!(!app.world().is_alive(gone));
    assert!(app.world().read::<Stats>().get(bare).is_none());
}

#[test]
fn a_save_and_load_keep_the_stats_and_the_time_each_modifier_has_left() {
    let folder = std::env::temp_dir().join(format!("nadir-stats-save-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    let (mut app, ids) = app();
    app.world().resource_mut::<Saves>().set_folder(&folder);
    let hero_id = app.world().resource_mut::<SaveIds>().assign();
    let mut stats = Stats::new(&app.world().resource());
    stats.0.set_base(ids.speed, 100.0);
    stats.0.insert_tags(ids.burning);
    let hero = app
        .world_mut()
        .spawn()
        .with(hero_id)
        .with(Player)
        .with(Transform::at(Vec2::new(3.0, 4.0)))
        .with(stats)
        .id();
    boost(&app, hero, ids, 50);
    let gone = boost(&app, hero, ids, 20);
    change(&app, hero, |stats, _| {
        stats.0.remove(gone);
        let aura = Modifier::new(ids.speed, Op::Group(ids.aura), 10.0, ARMOR);
        stats.0.add(aura.when(ids.burning).unless(ids.docked));
        stats.0.add(Modifier::new(ids.hull, Op::Flat, 0.5, ARMOR));
    });
    run(&mut app, hero, ids, 30);
    app.world().resource_mut::<Saves>().save("slot1");
    run(&mut app, hero, ids, 1);
    let saved = app.world().read::<Stats>().get(hero).cloned();
    let saved = saved.expect("the hero has stats");
    assert_eq!(saved.value(ids.speed), 160.0);

    // What the save holds.
    let file = read_file(&folder.join("slot1.ksav"), Limits::default()).expect("the save");
    let entity = file.data.entities.first().expect("the hero");
    let (_, written) = entity
        .components
        .iter()
        .find(|(name, _)| name == "Stats")
        .expect("the stats are saved");
    let expected = json::parse(
        r#"{
            "base": {"speed": 100.0, "hull": 0.0},
            "tags": ["burning"],
            "modifiers": [
                {"id": 0, "stat": "speed", "op": "Percent", "value": 50.0, "source": 1, "until": 50},
                {"id": 2, "stat": "speed", "op": {"Group": "aura"}, "value": 10.0, "source": 2,
                 "needs": ["burning"], "unless": ["docked"]},
                {"id": 3, "stat": "hull", "op": "Flat", "value": 0.5, "source": 2}
            ],
            "next_id": 4
        }"#,
        Limits::default(),
    )
    .expect("the test's JSON");
    assert_eq!(written, &expected);

    // The run goes on, and the boost goes at tick 50.
    let went = |speeds: &[f32]| speeds.iter().position(|&speed| speed == 110.0);
    assert_eq!(timers(&app).tick(), 31);
    assert_eq!(went(&run(&mut app, hero, ids, 25)), Some(18));

    // After the load, the block is as it was, and the boost goes at the
    // same tick.
    app.world().resource_mut::<Saves>().load("slot1");
    app.update(TICK, &[]);
    let new_hero = {
        let saved_ids = app.world().read::<SaveId>();
        let mut found = saved_ids.iter().filter(|&(_, &id)| id == hero_id);
        found.next().expect("the hero came back").0
    };
    assert_ne!(new_hero, hero);
    assert_eq!(app.world().read::<Stats>().get(new_hero), Some(&saved));
    assert_eq!(timers(&app).tick(), 31);
    assert_eq!(went(&run(&mut app, new_hero, ids, 25)), Some(18));
    let _ = fs::remove_dir_all(&folder);
}

fn parse(text: &str) -> Value {
    json::parse(text, Limits::default()).expect("the test's JSON")
}

/// The stats read from the JSON `text` in the context of `app`'s.
fn read(app: &App, text: &str) -> Result<Stats, ReflectError> {
    reflect_context(app.world(), "ship.kbj", |mut cx| {
        Stats::from_value(&parse(text), &mut cx)
    })
}

#[test]
fn stats_that_a_prefab_writes_by_hand_need_few_members() {
    let (app, ids) = app();
    let empty = read(&app, "{}").expect("no member is needed");
    assert_eq!(empty, Stats::new(&app.world().resource()));

    let stats = read(
        &app,
        r#"{
            "base": {"speed": 80},
            "tags": ["docked"],
            "modifiers": [
                {"stat": "speed", "op": "Flat", "value": 20},
                {"id": 7, "stat": "speed", "op": "Multiply", "value": 2, "source": 3},
                {"stat": "hull", "op": "Flat", "value": 1, "needs": ["docked"]}
            ]
        }"#,
    )
    .expect("the stats");
    assert_eq!(
        (stats.value(ids.speed), stats.value(ids.hull)),
        (200.0, 1.0)
    );
    assert_eq!(stats.0.tags(), ids.docked);
    let given: Vec<(u64, u64)> = stats
        .0
        .modifiers()
        .iter()
        .map(|applied| (applied.id.number(), applied.modifier.source.0))
        .collect();
    // Those without an id come after the greatest given, in their order.
    assert_eq!(given, [(8, 0), (7, 3), (9, 0)]);
    assert_eq!(stats.0.next_id().number(), 10);
}

#[test]
fn a_value_applied_over_stats_changes_what_it_names() {
    let (app, ids) = app();
    let apply = |stats: &mut Stats, text: &str| {
        reflect_context(app.world(), "ship.kbj", |mut cx| {
            stats
                .apply_value(&parse(text), &mut cx)
                .expect("it applies");
            cx.warnings().len()
        })
    };
    let prefab = r#"{
        "base": {"speed": 80, "hull": 300},
        "tags": ["docked"],
        "modifiers": [{"stat": "speed", "op": "Flat", "value": 20}]
    }"#;
    let mut stats = read(&app, prefab).expect("the stats");
    // As a prefab that extends another: one base, and the rest stays.
    assert_eq!(apply(&mut stats, r#"{"base": {"speed": 50}}"#), 0);
    assert_eq!(
        (stats.value(ids.speed), stats.value(ids.hull)),
        (70.0, 300.0)
    );
    assert_eq!(
        (stats.0.tags(), stats.0.next_id().number()),
        (ids.docked, 1)
    );
    // Each list is replaced whole.
    apply(&mut stats, r#"{"tags": ["burning"]}"#);
    assert_eq!(stats.0.tags(), ids.burning);
    apply(
        &mut stats,
        r#"{"modifiers": [{"stat": "hull", "op": "Flat", "value": 5}]}"#,
    );
    assert_eq!(
        (stats.value(ids.speed), stats.value(ids.hull)),
        (50.0, 305.0)
    );
    assert_eq!(stats.0.modifiers()[0].id.number(), 1);
    apply(&mut stats, r#"{"next_id": 40}"#);
    assert_eq!(stats.0.next_id().number(), 40);
    assert_eq!(stats.0.modifiers().len(), 1);
    // A member that stats have not got is a warning.
    assert_eq!(apply(&mut stats, r#"{"caps": {}}"#), 1);

    // A save's stats over their prefab's are the save's: a base of 0 too.
    let mut saved = Stats::new(&app.world().resource());
    saved.0.set_base(ids.speed, 7.0);
    saved
        .0
        .add(Modifier::new(ids.hull, Op::Percent, 1.0, BOOST));
    let written = reflect_context(app.world(), "slot.ksav", |mut cx| saved.to_value(&mut cx));
    reflect_context(app.world(), "slot.ksav", |mut cx| {
        stats.apply_value(&written, &mut cx).expect("it applies");
    });
    assert_eq!(stats, saved);
}

#[test]
fn stats_that_do_not_fit_are_refused_and_say_where() {
    let (app, _) = app();
    let error = |text: &str| {
        let error = read(&app, text).expect_err("refused");
        let text = error.to_string();
        let at = text.strip_prefix("ship.kbj: ").expect("the source");
        at.to_string()
    };
    let modifier = |members: &str| error(&format!(r#"{{"modifiers": [{members}]}}"#));
    let ops = "`\"Flat\"`, `\"Percent\"`, `\"Multiply\"` or `{\"Group\": \"<name>\"}`";
    let cases = [
        (
            error("[]"),
            "expected an entity's stats, an object, found an array".to_string(),
        ),
        (
            error(r#"{"base": 3}"#),
            "at `base`: expected an object of the stats' bases, found an integer".to_string(),
        ),
        (
            error(r#"{"base": {"spede": 3}}"#),
            "at `base`: there is no stat named `spede`".to_string(),
        ),
        (
            error(r#"{"base": {"speed": "fast"}}"#),
            "at `base.speed`: expected a number, found a string".to_string(),
        ),
        (
            error(r#"{"base": {"speed": 1e40}}"#),
            format!("at `base.speed`: {} does not fit in a `f32`", 1e40f64),
        ),
        (
            error(r#"{"tags": "docked"}"#),
            "at `tags`: expected an array of tags' names, found a string".to_string(),
        ),
        (
            error(r#"{"tags": ["docked", 3]}"#),
            "at `tags[1]`: expected a tag's name, found an integer".to_string(),
        ),
        (
            error(r#"{"tags": ["dokced"]}"#),
            "at `tags[0]`: there is no stat tag named `dokced`".to_string(),
        ),
        (
            error(r#"{"next_id": -1}"#),
            "at `next_id`: -1 does not fit in a `u64`".to_string(),
        ),
        (
            error(r#"{"next_id": "9223372036854775808"}"#),
            "at `next_id`: 9223372036854775808 does not fit in a `ModifierId`".to_string(),
        ),
        (
            error(r#"{"modifiers": {}}"#),
            "at `modifiers`: expected an array of modifiers, found an object".to_string(),
        ),
        (
            modifier("3"),
            "at `modifiers[0]`: expected a modifier, an object, found an integer".to_string(),
        ),
        (
            modifier(r#"{"op": "Flat", "value": 1}"#),
            "at `modifiers[0]`: `stat` is missing".to_string(),
        ),
        (
            modifier(r#"{"stat": "speed", "value": 1}"#),
            "at `modifiers[0]`: `op` is missing".to_string(),
        ),
        (
            modifier(r#"{"stat": "speed", "op": "Flat"}"#),
            "at `modifiers[0]`: `value` is missing".to_string(),
        ),
        (
            modifier(r#"{"stat": 3}"#),
            "at `modifiers[0].stat`: expected a stat's name, found an integer".to_string(),
        ),
        (
            modifier(r#"{"stat": "spede"}"#),
            "at `modifiers[0].stat`: there is no stat named `spede`".to_string(),
        ),
        (
            modifier(r#"{"op": "Add"}"#),
            "at `modifiers[0].op`: `Add` is not a `Op`: it is one of Flat, Percent, Multiply, Group"
                .to_string(),
        ),
        (
            modifier(r#"{"op": {"Groop": "aura"}}"#),
            "at `modifiers[0].op`: `Groop` is not a `Op`: it is one of Flat, Percent, Multiply, Group"
                .to_string(),
        ),
        (
            modifier(r#"{"op": {}}"#),
            format!("at `modifiers[0].op`: expected {ops}, found an object"),
        ),
        (
            modifier(r#"{"op": 1}"#),
            format!("at `modifiers[0].op`: expected {ops}, found an integer"),
        ),
        (
            modifier(r#"{"op": {"Group": 1}}"#),
            "at `modifiers[0].op.Group`: expected a stacking group's name, found an integer"
                .to_string(),
        ),
        (
            modifier(r#"{"op": {"Group": "arua"}}"#),
            "at `modifiers[0].op.Group`: there is no stacking group named `arua`".to_string(),
        ),
        (
            modifier(r#"{"value": null}"#),
            "at `modifiers[0].value`: expected a number, found null".to_string(),
        ),
        (
            modifier(r#"{"source": -3}"#),
            "at `modifiers[0].source`: -3 does not fit in a `u64`".to_string(),
        ),
        (
            modifier(r#"{"needs": ["x"]}"#),
            "at `modifiers[0].needs[0]`: there is no stat tag named `x`".to_string(),
        ),
        (
            modifier(r#"{"unless": ["x"]}"#),
            "at `modifiers[0].unless[0]`: there is no stat tag named `x`".to_string(),
        ),
        (
            modifier(r#"{"until": "soon"}"#),
            "at `modifiers[0].until`: expected an integer, found a string".to_string(),
        ),
        (
            modifier(
                r#"{"id": 4, "stat": "speed", "op": "Flat", "value": 1},
                   {"id": 5, "stat": "speed", "op": "Flat", "value": 1},
                   {"id": 4, "stat": "hull", "op": "Flat", "value": 1}"#,
            ),
            "at `modifiers[2].id`: expected an id that no other modifier has, found an integer"
                .to_string(),
        ),
        (
            // The next id after it is one that no block gives.
            modifier(r#"{"id": 9223372036854775807, "stat": "hull", "op": "Flat", "value": 1}"#),
            "at `modifiers`: 9223372036854775808 does not fit in a `ModifierId`".to_string(),
        ),
    ];
    for (found, expected) in cases {
        assert_eq!(found, expected);
    }

    // Binary files can hold numbers that JSON cannot.
    for bad in [f64::NAN, f64::INFINITY] {
        let base = Value::Object(vec![pair("speed", Value::Float(bad))]);
        let value = Value::Object(vec![pair("base", base)]);
        let error = reflect_context(app.world(), "slot.ksav", |mut cx| {
            Stats::from_value(&value, &mut cx).expect_err("refused")
        });
        assert_eq!(error.path, "base.speed");
        assert!(matches!(error.kind, ReflectErrorKind::OutOfRange { .. }));
    }
}

#[test]
fn a_reader_without_the_game_s_stats_says_what_it_needs() {
    let app = App::new(Config::default());
    let error = read(&app, "{}").expect_err("refused");
    assert_eq!(
        error.to_string(),
        "ship.kbj: reading this needs the game's stats, which `App::add_stats` gives, \
         which the reader was not given"
    );
}

#[test]
fn a_game_without_stats_saves_no_timers_for_them() {
    use nadir_scene::TypeRegistry;
    let saved = |app: &App| {
        let registry = app.world().resource::<TypeRegistry>();
        let names: Vec<&str> = registry.iter().map(|it| it.name()).collect();
        names.contains(&"Stats")
    };
    let mut without = App::new(Config::default());
    without.update(TICK, &[]);
    assert!(!saved(&without));
    assert!(!without.world().contains_resource::<Arc<StatDefs>>());
    let (with, _) = app();
    assert!(saved(&with));
    assert!(with.world().contains_resource::<Arc<StatDefs>>());
}

#[test]
#[should_panic(expected = "`App::add_stats` was called twice: a game has one table of stats")]
fn a_game_gives_its_stats_once() {
    let (app, _) = app();
    let _ = app.add_stats(StatDefs::new());
}

/// Ticks in which 200 ships' boosts end and begin again, their tags turn on
/// and off, their bases change and their contributions are read allocate
/// nothing, once the buffers have grown to the most they hold.
#[cfg(feature = "dev")]
#[test]
fn a_frame_of_ticks_of_changing_stats_allocates_nothing() {
    use crate::TickStats;

    /// How many modifiers the ticks added, and the sum of what they read.
    #[derive(Default)]
    struct Done {
        added: usize,
        total: f64,
    }
    fn battle(world: &World, tick: &Tick) {
        let ids = *world.resource::<Ids>();
        let mut timers = world.resource_mut::<Timers>();
        let mut done = world.resource_mut::<Done>();
        for (index, (entity, stats)) in world.write::<Stats>().iter_mut().enumerate() {
            let boosted = stats.0.modifiers().iter().any(|it| it.until.is_some());
            if !boosted {
                let ticks = [1, 3, 5][index % 3];
                let modifier = Modifier::new(ids.speed, Op::Percent, 50.0, BOOST);
                stats.add_for(ticks, modifier.unless(ids.docked), entity, &mut timers);
                done.added += 1;
            }
            if tick.index.is_multiple_of(2) {
                stats.0.insert_tags(ids.burning);
            } else {
                stats.0.remove_tags(ids.burning);
            }
            stats.0.set_base(ids.hull, (tick.index % 7) as f32);
            stats.0.remove_source(ARMOR);
            stats
                .0
                .add(Modifier::new(ids.hull, Op::Group(ids.aura), 10.0, ARMOR));
            let parts = stats.0.contributions(ids.speed);
            done.total += parts.map(|part| f64::from(part.amount)).sum::<f64>();
        }
    }
    let (app, ids) = app();
    let mut app = app
        .insert_resource(ids)
        .insert_resource(Done::default())
        .add_fixed_system(FixedStage::Gameplay, "battle", battle);
    for _ in 0..200 {
        let ship = ship(&mut app, ids);
        let fire = Modifier::new(ids.speed, Op::Multiply, 0.5, SourceId(3));
        change(&app, ship, |stats, _| {
            stats.0.add(fire.when(ids.burning));
        });
    }
    for _ in 0..4 {
        app.update(Duration::from_secs(1), &[]);
    }
    *app.world().resource_mut::<Done>() = Done::default();
    let start = nadir_platform::thread_alloc_counts();
    app.update(Duration::from_secs(1), &[]);
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(app.world().resource::<TickStats>().ticks, 15);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
    // In 15 ticks, a boost of 1 tick is added 15 times, of 3 five times and
    // of 5 three times, to 67, 67 and 66 ships.
    let done = app.world().resource::<Done>();
    assert_eq!(done.added, 67 * 15 + 67 * 5 + 66 * 3);
    assert!(done.total > 0.0);
}
