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

//! Groups: which an entity is in, what stands still while its group is
//! stopped and how it goes on, what a hidden one leaves out of the frame,
//! and the tile grid in use. The timers, the stats, the trails, the
//! particles and the sound have their own tests of groups, beside them.

use std::num::NonZeroU32;
use std::time::Duration;

use nadir_assets::Handle;
use nadir_collision::{LayerMask, PathRequest, PathResult, Shape, TileGrid};
use nadir_core::time::Tick;
use nadir_core::{GenIndex, IVec2, Rect, Vec2, log};
use nadir_ecs::{Events, FixedStage, ResMut};
use nadir_render::{RenderFrame, Texture};
use nadir_scene::{GameState, StateMachine};

use super::*;
use crate::{
    Animator, App, Clip, ClipFrame, Clips, Collider, Collisions, Config, Facing, Hull, Navigation,
    Playback, Sprite, Steering, Transform, TriggerEnter, TriggerExit, Velocity,
};

/// A frame of one tick.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// The test's other group, beside the main one.
const BATTLE: Group = Group(1);

fn app() -> App {
    App::new(Config::default())
}

/// Runs `ticks` frames of one tick.
fn run(app: &mut App, ticks: usize) {
    for _ in 0..ticks {
        app.update(TICK, &[]);
    }
}

fn groups(app: &App) -> ResMut<'_, Groups> {
    app.world().resource_mut::<Groups>()
}

/// Where `entity` is.
fn place(app: &App, entity: Entity) -> Vec2 {
    let transforms = app.world().read::<Transform>();
    transforms.get(entity).expect("it has a place").position
}

/// Puts `entity` at `position`.
fn put(app: &App, entity: Entity, position: Vec2) {
    let mut transforms = app.world().write::<Transform>();
    transforms.get_mut(entity).expect("it has a place").position = position;
}

fn circle(radius: f32) -> Shape {
    Shape::Circle { radius }
}

// -- the group of an entity --------------------------------------------------------

/// A child of `parent`, at no offset.
fn child_of(parent: Entity) -> Parent {
    Parent {
        entity: parent,
        offset: Vec2::ZERO,
        rotation: 0.0,
    }
}

fn groups_of<const N: usize>(app: &App, entities: [Entity; N]) -> [Group; N] {
    let groups = EntityGroups::new(app.world());
    entities.map(|entity| groups.group(entity))
}

#[test]
fn an_entity_is_in_its_own_group_or_its_nearest_parents_or_the_main_one() {
    let mut app = app();
    let world = app.world_mut();
    let station = world.spawn().id();
    let ship = world.spawn().with(BATTLE).id();
    let turret = world.spawn().with(child_of(ship)).id();
    let barrel = world.spawn().with(child_of(turret)).id();
    let shield = world.spawn().with(child_of(ship)).with(Group(9)).id();
    let spark = world.spawn().with(child_of(shield)).id();
    let lamp = world.spawn().with(child_of(station)).id();
    assert_eq!(
        groups_of(&app, [station, ship, turret, barrel, shield, spark, lamp]),
        [
            Group::MAIN,
            BATTLE,
            BATTLE,
            BATTLE,
            Group(9),
            Group(9),
            Group::MAIN
        ]
    );
    // Despawned, it is in none of its own, and its children in none of its.
    app.world_mut().despawn(ship);
    assert_eq!(
        groups_of(&app, [ship, turret, shield]),
        [Group::MAIN, Group::MAIN, Group(9)]
    );
}

#[test]
fn a_parent_s_group_is_looked_for_up_to_8_parents_away() {
    let mut app = app();
    let world = app.world_mut();
    let mut chain = vec![world.spawn().with(BATTLE).id()];
    for parents in 1..=9 {
        let child = child_of(chain[parents - 1]);
        chain.push(world.spawn().with(child).id());
    }
    let (one, other) = (world.spawn().id(), world.spawn().id());
    world.write::<Parent>().insert(one, child_of(other));
    world.write::<Parent>().insert(other, child_of(one));
    let found = EntityGroups::new(app.world());
    for (parents, &entity) in chain.iter().enumerate() {
        let expected = if parents <= 8 { BATTLE } else { Group::MAIN };
        assert_eq!(found.group(entity), expected, "{parents} parents away");
    }
    assert_eq!(found.group(one), Group::MAIN, "its parents loop");
}

// -- what runs and what is drawn ---------------------------------------------------

#[test]
fn a_group_runs_and_is_drawn_unless_it_is_stopped_or_hidden() {
    const ALL: [Group; 4] = [Group::MAIN, BATTLE, Group(500), Group(u16::MAX)];
    fn state(groups: &Groups) -> [(bool, bool); 4] {
        ALL.map(|group| (groups.is_running(group), groups.is_shown(group)))
    }
    let mut groups = Groups::default();
    assert_eq!(state(&groups), [(true, true); 4]);
    groups.sleep(Group(u16::MAX));
    groups.stop(Group(500));
    groups.hide(BATTLE);
    groups.sleep(Group::MAIN);
    assert_eq!(
        state(&groups),
        [(false, false), (true, false), (false, true), (false, false)]
    );
    assert_eq!(groups.stopped(), [Group::MAIN, Group(500), Group(u16::MAX)]);
    // Stopped twice, it is started once.
    groups.stop(Group(500));
    groups.start(Group(500));
    groups.hide(BATTLE);
    groups.show(BATTLE);
    assert_eq!(
        state(&groups),
        [(false, false), (true, true), (true, true), (false, false)]
    );
    groups.wake(Group(u16::MAX));
    groups.wake(Group::MAIN);
    // Awake already.
    groups.wake(BATTLE);
    assert_eq!(groups, Groups::default());
}

#[test]
fn an_entity_runs_and_is_drawn_as_its_group_is() {
    let mut app = app();
    let world = app.world_mut();
    let station = world.spawn().id();
    let ship = world.spawn().with(BATTLE).id();
    let turret = world.spawn().with(child_of(ship)).id();
    let state = |app: &App| {
        let groups = EntityGroups::new(app.world());
        [station, ship, turret].map(|entity| (groups.is_running(entity), groups.is_shown(entity)))
    };
    assert_eq!(state(&app), [(true, true); 3]);
    groups(&app).stop(BATTLE);
    assert_eq!(state(&app), [(true, true), (false, true), (false, true)]);
    groups(&app).hide(Group::MAIN);
    assert_eq!(state(&app), [(true, false), (false, true), (false, true)]);
}

// -- movement ----------------------------------------------------------------------

#[test]
fn a_stopped_group_s_entities_stand_still_and_go_on_from_there() {
    let mut app = app();
    let world = app.world_mut();
    let moving = Velocity(Vec2::new(90.0, 30.0));
    // One moves freely in the main group. In the battle, one slides, one
    // moves freely, and one moves freely with a hull.
    let free = world.spawn().with(Transform::default()).with(moving).id();
    let in_battle = [0.0, 50.0, 100.0].map(|y| {
        let at = Transform::at(Vec2::new(0.0, y));
        world.spawn().with(at).with(moving).with(BATTLE).id()
    });
    let solid = Collider::solid(circle(4.0));
    world.write::<Collider>().insert(in_battle[0], solid);
    world
        .write::<Hull>()
        .insert(in_battle[2], Hull::new([solid]));
    let places = |app: &App| in_battle.map(|entity| place(app, entity));

    // Where the free one is after each tick.
    let mut way = vec![Vec2::ZERO];
    let mut step = |app: &mut App, ticks: usize| {
        for _ in 0..ticks {
            run(app, 1);
            way.push(place(app, free));
        }
        way.clone()
    };
    step(&mut app, 3);
    groups(&app).stop(BATTLE);
    let stopped = places(&app);
    step(&mut app, 4);
    assert_eq!(places(&app), stopped);
    groups(&app).start(BATTLE);
    let way = step(&mut app, 2);
    // Five ticks in all, of the main group's nine.
    for (entity, y) in in_battle.into_iter().zip([0.0, 50.0, 100.0]) {
        let went = place(&app, entity) - Vec2::new(0.0, y);
        assert!(
            (went - way[5]).length() < 1e-4,
            "{went:?}, not {:?}",
            way[5]
        );
        let velocities = app.world().read::<Velocity>();
        assert_eq!(velocities.get(entity), Some(&moving));
    }
}

/// How many colliders a system in `Input`, the tick's first stage, found
/// about the origin in each tick.
#[derive(Default)]
struct Found(Vec<usize>);

fn look(world: &World, _tick: &Tick) {
    let mut found = Vec::new();
    let around = Rect::new(Vec2::splat(-100.0), Vec2::splat(100.0));
    let collisions = world.resource::<Collisions>();
    collisions.world().aabb(around, LayerMask::ALL, &mut found);
    world.resource_mut::<Found>().0.push(found.len());
}

#[test]
fn a_stopped_group_s_colliders_are_gone_before_the_tick_s_first_game_system() {
    let mut app =
        app()
            .insert_resource(Found::default())
            .add_fixed_system(FixedStage::Input, "look", look);
    let world = app.world_mut();
    let rock = Collider::solid(circle(4.0));
    world.spawn().with(Transform::default()).with(rock);
    let apart = Transform::at(Vec2::new(50.0, 0.0));
    world.spawn().with(apart).with(rock).with(BATTLE);
    run(&mut app, 2);
    groups(&app).stop(BATTLE);
    run(&mut app, 2);
    // While paused too.
    app.world()
        .resource_mut::<StateMachine>()
        .set(GameState::Paused);
    groups(&app).start(BATTLE);
    run(&mut app, 2);
    // In the first tick, no tick had built the world yet.
    let found = app.world().resource::<Found>();
    assert_eq!(found.0, [0, 2, 1, 1, 2, 2]);
}

#[test]
fn a_mover_goes_through_a_stopped_group_and_is_stopped_by_one_that_runs() {
    for stopped in [false, true] {
        let mut app = app();
        let world = app.world_mut();
        let wall = Shape::Aabb {
            half: Vec2::new(4.0, 40.0),
        };
        world
            .spawn()
            .with(Transform::at(Vec2::new(30.0, 0.0)))
            .with(Collider::solid(wall))
            .with(BATTLE);
        let mover = world
            .spawn()
            .with(Transform::default())
            .with(Collider::solid(circle(4.0)))
            .with(Velocity(Vec2::new(120.0, 0.0)))
            .id();
        if stopped {
            groups(&app).stop(BATTLE);
        }
        run(&mut app, 60);
        let x = place(&app, mover).x;
        if stopped {
            assert!((x - 120.0).abs() < 1e-2, "{x}");
        } else {
            assert!((x - 22.0).abs() < 0.1, "{x}");
        }
    }
}

// -- triggers ----------------------------------------------------------------------

/// What `nadir::triggers` said: a pair that began (`true`) or ended, by its
/// trigger and the other.
#[derive(Default)]
struct Pairs(Vec<(bool, Entity, Entity)>);

fn hear(world: &World, _tick: &Tick) {
    let mut pairs = world.resource_mut::<Pairs>();
    for enter in world.resource::<Events<TriggerEnter>>().tick_events() {
        pairs.0.push((true, enter.trigger, enter.other));
    }
    for exit in world.resource::<Events<TriggerExit>>().tick_events() {
        pairs.0.push((false, exit.trigger, exit.other));
    }
}

/// An app that hears the triggers, with a zone at the origin and a ship in
/// it, each in its group.
fn zone_and_ship(zone_in: Group, ship_in: Group) -> (App, Entity, Entity) {
    let mut app =
        app()
            .insert_resource(Pairs::default())
            .add_fixed_system(FixedStage::Cleanup, "hear", hear);
    let world = app.world_mut();
    let zone = world
        .spawn()
        .with(Transform::default())
        .with(Collider::trigger(circle(20.0)))
        .with(zone_in)
        .id();
    let ship = world
        .spawn()
        .with(Transform::at(Vec2::new(10.0, 0.0)))
        .with(Collider::solid(circle(4.0)))
        .with(ship_in)
        .id();
    (app, zone, ship)
}

/// Runs `ticks` ticks, and gives back what was heard in them.
fn heard(app: &mut App, ticks: usize) -> Vec<(bool, Entity, Entity)> {
    run(app, ticks);
    std::mem::take(&mut app.world().resource_mut::<Pairs>().0)
}

const AWAY: Vec2 = Vec2::new(500.0, 0.0);

#[test]
fn a_pair_that_overlaps_as_its_group_stops_goes_on_as_the_group_starts() {
    // Both stopped, or one of them.
    for (zone_in, ship_in) in [
        (BATTLE, BATTLE),
        (BATTLE, Group::MAIN),
        (Group::MAIN, BATTLE),
    ] {
        let (mut app, zone, ship) = zone_and_ship(zone_in, ship_in);
        assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
        groups(&app).stop(BATTLE);
        assert_eq!(heard(&mut app, 3), []);
        groups(&app).start(BATTLE);
        assert_eq!(heard(&mut app, 3), []);
        // It ends as any does.
        put(&app, ship, AWAY);
        assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);
        // And begins again.
        put(&app, ship, Vec2::ZERO);
        assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
    }
}

#[test]
fn a_pair_that_parts_while_its_group_is_stopped_ends_once_the_group_starts() {
    for (zone_in, ship_in) in [(BATTLE, BATTLE), (Group::MAIN, BATTLE)] {
        let (mut app, zone, ship) = zone_and_ship(zone_in, ship_in);
        assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
        groups(&app).stop(BATTLE);
        assert_eq!(heard(&mut app, 1), []);
        put(&app, ship, AWAY);
        assert_eq!(heard(&mut app, 2), []);
        groups(&app).start(BATTLE);
        assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);
        put(&app, ship, Vec2::ZERO);
        assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
    }
}

#[test]
fn a_pair_ends_at_once_when_no_stopped_entity_of_it_is_left() {
    // The zone runs on, and the ship is despawned asleep.
    let (mut app, zone, ship) = zone_and_ship(Group::MAIN, BATTLE);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    groups(&app).stop(BATTLE);
    assert_eq!(heard(&mut app, 1), []);
    app.world_mut().despawn(ship);
    assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);

    // Despawned in the tick that its group stops in, as the main group,
    // where a dead entity counts, is stopped too.
    let (mut app, zone, ship) = zone_and_ship(BATTLE, BATTLE);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    groups(&app).stop(BATTLE);
    groups(&app).stop(Group::MAIN);
    app.world_mut().despawn(ship);
    app.world_mut().despawn(zone);
    assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);
}

#[test]
fn a_pair_whose_other_half_is_gone_ends_once_the_stopped_half_runs() {
    let (mut app, zone, ship) = zone_and_ship(BATTLE, Group::MAIN);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    groups(&app).stop(BATTLE);
    app.world_mut().despawn(ship);
    assert_eq!(heard(&mut app, 2), []);
    groups(&app).start(BATTLE);
    assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);
}

#[test]
fn a_group_stopped_after_the_tick_s_movement_begins_no_pair_in_it() {
    let (app, zone, ship) = zone_and_ship(Group::MAIN, BATTLE);
    put(&app, ship, AWAY);
    // In the third tick, the ship jumps into the zone and its group stops.
    let mut app = app.add_fixed_system(FixedStage::Movement, "jump", |world, tick| {
        if tick.index == 2 {
            for (_, transform) in world.write::<Transform>().iter_mut() {
                transform.position = Vec2::ZERO;
            }
            world.resource_mut::<Groups>().stop(BATTLE);
        }
    });
    assert_eq!(heard(&mut app, 5), []);
    groups(&app).start(BATTLE);
    assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
}

#[test]
fn a_group_started_after_the_tick_s_movement_begins_its_pairs_in_it() {
    let (app, zone, ship) = zone_and_ship(Group::MAIN, BATTLE);
    let mut app = app.add_fixed_system(FixedStage::Movement, "start", |world, tick| {
        if tick.index == 2 {
            world.resource_mut::<Groups>().start(BATTLE);
        }
    });
    groups(&app).stop(BATTLE);
    assert_eq!(heard(&mut app, 2), []);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    assert_eq!(heard(&mut app, 2), []);
}

#[test]
fn a_pair_ends_though_groups_stopped_and_started_since_its_entity_went() {
    let (mut app, zone, ship) = zone_and_ship(Group::MAIN, Group::MAIN);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    // Paused, no tick looks for pairs, but each change of a group rebuilds
    // the collision world.
    let set = |app: &App, state| app.world().resource_mut::<StateMachine>().set(state);
    set(&app, GameState::Paused);
    app.world_mut().despawn(ship);
    for _ in 0..2 {
        groups(&app).stop(BATTLE);
        assert_eq!(heard(&mut app, 1), []);
        groups(&app).start(BATTLE);
        assert_eq!(heard(&mut app, 1), []);
    }
    set(&app, GameState::InGame);
    assert_eq!(heard(&mut app, 2), [(false, zone, ship)]);
}

/// The entity that [`switch`] changes in the next tick, with the group and the
/// place that it gives it.
struct Switch(Option<(Entity, Group, Vec2)>);

/// Changes an entity's own group, as the engine's systems of its stage have
/// run.
fn switch(world: &World, _tick: &Tick) {
    let next = world.resource_mut::<Switch>().0.take();
    if let Some((entity, group, at)) = next {
        world.write::<Group>().insert(entity, group);
        let mut transforms = world.write::<Transform>();
        transforms.get_mut(entity).expect("it has a place").position = at;
    }
}

/// A [`zone_and_ship`] with the system [`switch`] in `stage`.
fn with_switch(stage: FixedStage, zone_in: Group, ship_in: Group) -> (App, Entity, Entity) {
    let (app, zone, ship) = zone_and_ship(zone_in, ship_in);
    let app = app
        .insert_resource(Switch(None))
        .add_fixed_system(stage, "switch", switch);
    (app, zone, ship)
}

/// Has the next tick put `entity` in `group`, at `at`.
fn switch_to(app: &App, entity: Entity, group: Group, at: Vec2) {
    app.world().resource_mut::<Switch>().0 = Some((entity, group, at));
}

#[test]
fn a_pair_goes_on_as_its_entity_leaves_a_stopped_group_in_any_stage() {
    let inside = Vec2::new(5.0, 0.0);
    for stage in FixedStage::ALL {
        for (zone_in, ship_in) in [(BATTLE, Group::MAIN), (Group::MAIN, BATTLE)] {
            let (mut app, zone, ship) = with_switch(stage, zone_in, ship_in);
            assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
            groups(&app).stop(BATTLE);
            assert_eq!(heard(&mut app, 2), []);
            let asleep = if zone_in == BATTLE { zone } else { ship };
            switch_to(&app, asleep, Group::MAIN, inside);
            assert_eq!(heard(&mut app, 3), [], "{stage:?}");
            // It ends as any does.
            put(&app, ship, AWAY);
            assert_eq!(heard(&mut app, 2), [(false, zone, ship)], "{stage:?}");

            // One that is out of the zone by then has ended, once.
            put(&app, ship, inside);
            app.world().write::<Group>().insert(asleep, BATTLE);
            groups(&app).start(BATTLE);
            assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
            groups(&app).stop(BATTLE);
            assert_eq!(heard(&mut app, 2), []);
            switch_to(&app, asleep, Group::MAIN, AWAY);
            assert_eq!(heard(&mut app, 3), [(false, zone, ship)], "{stage:?}");
        }
    }
}

#[test]
fn a_pair_that_changes_as_its_entity_joins_a_stopped_group_is_heard_of_later() {
    for stage in FixedStage::ALL {
        let (mut app, zone, ship) = with_switch(stage, Group::MAIN, Group::MAIN);
        put(&app, ship, AWAY);
        groups(&app).stop(BATTLE);
        assert_eq!(heard(&mut app, 2), []);
        // Into the zone and out of the map's time at once: it has not entered
        // until its group runs.
        switch_to(&app, ship, BATTLE, Vec2::ZERO);
        assert_eq!(heard(&mut app, 3), [], "{stage:?}");
        groups(&app).start(BATTLE);
        assert_eq!(heard(&mut app, 2), [(true, zone, ship)], "{stage:?}");

        // And out of the zone: it has not left.
        groups(&app).stop(BATTLE);
        app.world().write::<Group>().insert(ship, Group::MAIN);
        assert_eq!(heard(&mut app, 2), []);
        switch_to(&app, ship, BATTLE, AWAY);
        assert_eq!(heard(&mut app, 3), [], "{stage:?}");
        groups(&app).start(BATTLE);
        assert_eq!(heard(&mut app, 2), [(false, zone, ship)], "{stage:?}");
    }
}

#[test]
fn a_pair_that_begins_in_a_stopped_group_is_heard_of_as_its_entity_is_back_at_once() {
    let (mut app, zone, ship) = with_switch(FixedStage::Movement, Group::MAIN, Group::MAIN);
    put(&app, ship, AWAY);
    groups(&app).stop(BATTLE);
    assert_eq!(heard(&mut app, 1), []);
    switch_to(&app, ship, BATTLE, Vec2::ZERO);
    assert_eq!(heard(&mut app, 1), []);
    // No tick's movement saw it in the stopped group.
    app.world().write::<Group>().insert(ship, Group::MAIN);
    assert_eq!(heard(&mut app, 3), [(true, zone, ship)]);
    // The same, but despawned: nothing began.
    put(&app, ship, AWAY);
    assert_eq!(heard(&mut app, 1), [(false, zone, ship)]);
    switch_to(&app, ship, BATTLE, Vec2::ZERO);
    assert_eq!(heard(&mut app, 1), []);
    app.world_mut().despawn(ship);
    assert_eq!(heard(&mut app, 3), []);
}

#[test]
fn a_pair_of_a_stopped_entity_s_hull_goes_on_as_a_collider_s_does() {
    let (mut app, zone, ship) = with_switch(FixedStage::Movement, Group::MAIN, BATTLE);
    let hull = Hull::new([Collider::solid(circle(4.0))]);
    app.world().write::<Hull>().insert(ship, hull);
    app.world().write::<Collider>().remove(ship);
    assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
    groups(&app).stop(BATTLE);
    assert_eq!(heard(&mut app, 2), []);
    switch_to(&app, ship, Group::MAIN, Vec2::ZERO);
    assert_eq!(heard(&mut app, 3), []);
}

#[test]
fn a_pair_ends_once_its_stopped_entity_runs_with_no_collider() {
    // Each takes the ship's colliders away while it sleeps. The last leaves
    // it a hull of no parts.
    let takes: [fn(&World, Entity); 3] = [
        |world, ship| {
            world.write::<Collider>().remove(ship);
        },
        |world, ship| {
            world.write::<Transform>().remove(ship);
        },
        |world, ship| {
            world.write::<Collider>().remove(ship);
            world.write::<Hull>().insert(ship, Hull::default());
        },
    ];
    for (case, take) in takes.into_iter().enumerate() {
        // Once as the group starts, and once as the ship leaves it.
        for leaves in [false, true] {
            let (mut app, zone, ship) = zone_and_ship(Group::MAIN, BATTLE);
            assert_eq!(heard(&mut app, 1), [(true, zone, ship)]);
            groups(&app).stop(BATTLE);
            assert_eq!(heard(&mut app, 1), []);
            take(app.world(), ship);
            assert_eq!(heard(&mut app, 2), [], "case {case}");
            if leaves {
                app.world().write::<Group>().insert(ship, Group::MAIN);
            } else {
                groups(&app).start(BATTLE);
            }
            assert_eq!(
                heard(&mut app, 3),
                [(false, zone, ship)],
                "case {case}, leaves: {leaves}"
            );
        }
    }
}

#[test]
fn a_collider_away_for_a_movement_ends_its_pairs_while_no_group_is_stopped() {
    let (app, zone, ship) = zone_and_ship(Group::MAIN, Group::MAIN);
    // Gives a collider back before the tick looks for its triggers.
    let mut app = app.add_fixed_system(FixedStage::Movement, "give_back", |world, _| {
        let mut colliders = world.write::<Collider>();
        for (entity, _) in world.read::<Transform>().iter() {
            if !colliders.contains(entity) {
                colliders.insert(entity, Collider::solid(circle(4.0)));
            }
        }
    });
    assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
    app.world().write::<Collider>().remove(ship);
    // Each change is heard of in its own tick: no entity of it is asleep.
    assert_eq!(heard(&mut app, 1), [(false, zone, ship)]);
    assert_eq!(heard(&mut app, 2), [(true, zone, ship)]);
}

// -- the tile grid -----------------------------------------------------------------

/// A grid of 4 × 4 cells, of which `solid` is.
fn walled(solid: IVec2) -> TileGrid {
    let mut grid = TileGrid::new(4, 4, 16.0, Vec2::ZERO);
    grid.set_solid(solid, true);
    grid
}

/// The solid cells of the grid in use.
fn walls(app: &App) -> Vec<IVec2> {
    let collisions = app.world().resource::<Collisions>();
    let grid = collisions.grid();
    let (width, height) = (grid.width() as i32, grid.height() as i32);
    (0..height)
        .flat_map(|y| (0..width).map(move |x| IVec2::new(x, y)))
        .filter(|&cell| grid.is_solid(cell))
        .collect()
}

#[test]
fn the_grid_in_use_is_that_of_the_first_group_that_runs_and_has_one() {
    let (map, arena, hall) = (IVec2::new(0, 0), IVec2::new(1, 1), IVec2::new(2, 2));
    let mut app = app();
    {
        let mut collisions = app.world().resource_mut::<Collisions>();
        collisions.set_group_grid(Group(7), walled(hall));
        collisions.set_group_grid(BATTLE, walled(arena));
        collisions.set_grid(walled(map));
    }
    // A grid is in use from when it is set, and a change of groups counts
    // from the next tick.
    for (stopped, expected) in [
        (&[][..], vec![map]),
        (&[Group::MAIN][..], vec![arena]),
        (&[BATTLE][..], vec![map]),
        (&[Group::MAIN, BATTLE][..], vec![hall]),
        (&[Group::MAIN, BATTLE, Group(7)][..], vec![]),
        (&[Group(7)][..], vec![map]),
    ] {
        {
            let mut groups = groups(&app);
            *groups = Groups::default();
            for &group in stopped {
                groups.stop(group);
            }
        }
        run(&mut app, 1);
        assert_eq!(walls(&app), expected, "with {stopped:?} stopped");
    }
    // Hidden, a group that runs keeps its walls.
    *groups(&app) = Groups::default();
    groups(&app).hide(Group::MAIN);
    run(&mut app, 1);
    assert_eq!(walls(&app), [map]);
    // A grid of no cells is none.
    app.world()
        .resource_mut::<Collisions>()
        .set_group_grid(Group::MAIN, TileGrid::empty());
    assert_eq!(walls(&app), [arena]);
    app.world()
        .resource_mut::<Collisions>()
        .set_group_grid(Group(7), TileGrid::empty());
    groups(&app).stop(BATTLE);
    run(&mut app, 1);
    assert_eq!(walls(&app), []);
}

#[test]
fn a_grid_keeps_its_changes_while_another_is_in_use() {
    let (map, arena) = (IVec2::new(0, 0), IVec2::new(1, 1));
    let (door, crater) = (IVec2::new(3, 0), IVec2::new(0, 3));
    let mut app = app();
    let dig = |app: &App, cell| {
        let mut collisions = app.world().resource_mut::<Collisions>();
        collisions.grid_mut().set_solid(cell, true);
    };
    {
        let mut collisions = app.world().resource_mut::<Collisions>();
        collisions.set_grid(walled(map));
        collisions.set_group_grid(BATTLE, walled(arena));
    }
    dig(&app, door);
    groups(&app).stop(Group::MAIN);
    run(&mut app, 1);
    assert_eq!(walls(&app), [arena]);
    dig(&app, crater);
    groups(&app).start(Group::MAIN);
    run(&mut app, 1);
    assert_eq!(walls(&app), [map, door]);
    groups(&app).stop(Group::MAIN);
    run(&mut app, 1);
    assert_eq!(walls(&app), [arena, crater]);
}

#[test]
fn a_grid_set_while_another_is_in_use_waits_for_its_group() {
    let (old, arena, new) = (IVec2::new(0, 0), IVec2::new(1, 1), IVec2::new(2, 2));
    let mut app = app();
    {
        let mut collisions = app.world().resource_mut::<Collisions>();
        collisions.set_grid(walled(old));
        collisions.set_group_grid(BATTLE, walled(arena));
    }
    groups(&app).stop(Group::MAIN);
    run(&mut app, 1);
    // With no group named, it is the main group's, which is stopped.
    app.world()
        .resource_mut::<Collisions>()
        .set_grid(walled(new));
    assert_eq!(walls(&app), [arena]);
    groups(&app).start(Group::MAIN);
    run(&mut app, 1);
    assert_eq!(walls(&app), [new]);
}

#[test]
fn a_grid_put_where_none_was_is_that_of_the_first_group_that_runs() {
    let mut app = app();
    groups(&app).stop(Group::MAIN);
    run(&mut app, 1);
    *app.world().resource_mut::<Collisions>().grid_mut() = walled(IVec2::ONE);
    groups(&app).stop(BATTLE);
    run(&mut app, 1);
    assert_eq!(walls(&app), []);
    groups(&app).start(BATTLE);
    run(&mut app, 1);
    assert_eq!(walls(&app), [IVec2::ONE]);
}

/// The records of the log so far that hold every one of `parts`.
fn logged(parts: &[&str]) -> usize {
    log::tail(log::RING_CAPACITY)
        .iter()
        .filter(|record| parts.iter().all(|part| record.contains(part)))
        .count()
}

#[test]
fn two_groups_that_run_with_a_grid_each_are_warned_of_once() {
    let parts = ["groups 31 and 32 both run", "group 31's alone"];
    let mut app = app();
    {
        let mut collisions = app.world().resource_mut::<Collisions>();
        collisions.set_group_grid(Group(32), walled(IVec2::ZERO));
        collisions.set_group_grid(Group(31), walled(IVec2::ONE));
    }
    groups(&app).stop(Group(32));
    run(&mut app, 2);
    assert_eq!(logged(&parts), 0);
    groups(&app).start(Group(32));
    run(&mut app, 3);
    assert_eq!(logged(&parts), 1);
    groups(&app).stop(Group(31));
    run(&mut app, 1);
    groups(&app).start(Group(31));
    run(&mut app, 1);
    assert_eq!(logged(&parts), 1);
}

// -- steering and paths ------------------------------------------------------------

#[test]
fn a_stopped_group_neither_steers_nor_is_steered_round() {
    let mut app = app();
    let world = app.world_mut();
    let wants = Vec2::new(60.0, 0.0);
    let mut spawn = |x: f32, group: Group| {
        let mut steering = Steering::new(6.0);
        steering.desired = if group == BATTLE { Vec2::ZERO } else { wants };
        world
            .spawn()
            .with(Transform::at(Vec2::new(x, 0.5)))
            .with(Collider::solid(circle(6.0)))
            .with(Velocity(Vec2::ONE))
            .with(steering)
            .with(group)
            .id()
    };
    let ship = spawn(0.0, Group::MAIN);
    // In its way.
    let buoy = spawn(30.0, BATTLE);
    let velocity = |app: &App, entity| {
        let velocities = app.world().read::<Velocity>();
        velocities.get(entity).expect("it has one").0
    };
    groups(&app).stop(BATTLE);
    run(&mut app, 2);
    assert_eq!(velocity(&app, ship), wants);
    assert_eq!(velocity(&app, buoy), Vec2::ONE, "as it was");
    groups(&app).start(BATTLE);
    run(&mut app, 2);
    assert_ne!(velocity(&app, ship), wants);
    assert_ne!(velocity(&app, buoy), Vec2::ONE);
    // Stopped after the last rebuild of the collision world, it is left out
    // all the same.
    put(&app, ship, Vec2::new(0.0, 0.5));
    let mut app = app.add_fixed_system(FixedStage::Gameplay, "stop", |world, _| {
        world.resource_mut::<Groups>().stop(BATTLE);
    });
    run(&mut app, 1);
    assert_eq!(velocity(&app, ship), wants);
}

#[test]
fn a_stopped_entity_s_path_waits_and_its_last_one_stays() {
    for navigation in [Navigation::new(), Navigation::in_background(1)] {
        let mut app = app().insert_resource(navigation);
        let world = app.world_mut();
        world
            .resource_mut::<Collisions>()
            .set_grid(TileGrid::new(12, 2, 16.0, Vec2::ZERO));
        let ship = world.spawn().with(BATTLE).id();
        let scout = world.spawn().id();
        let to = |x: f32| PathRequest::new(Vec2::new(8.0, 8.0), Vec2::new(x, 8.0));
        let ask = |app: &App, x| {
            let mut navigation = app.world().resource_mut::<Navigation>();
            navigation.request(ship, to(x));
            navigation.request(scout, to(x));
        };
        // Where each one's path ends, and whether it waits for another.
        let state = |app: &App| {
            let navigation = app.world().resource::<Navigation>();
            [ship, scout].map(|entity| {
                let end = match navigation.path(entity) {
                    Some(PathResult::Found(points)) => points.last().map(|end| end.x),
                    _ => None,
                };
                (end, navigation.is_pending(entity))
            })
        };
        ask(&app, 100.0);
        run(&mut app, 2);
        assert_eq!(state(&app), [(Some(100.0), false); 2]);
        groups(&app).stop(BATTLE);
        ask(&app, 180.0);
        run(&mut app, 4);
        assert_eq!(state(&app), [(Some(100.0), true), (Some(180.0), false)]);
        groups(&app).start(BATTLE);
        run(&mut app, 2);
        assert_eq!(state(&app), [(Some(180.0), false); 2]);
    }
}

// -- what is drawn -----------------------------------------------------------------

fn texture() -> Handle<Texture> {
    Handle::new(GenIndex::new(1, NonZeroU32::MIN))
}

/// Where the last frame drew each sprite, in the order it drew them.
fn drawn(app: &App) -> Vec<Vec2> {
    let frame = app.world().resource::<RenderFrame>();
    frame.sprites.iter().map(|draw| draw.position).collect()
}

#[test]
fn a_hidden_group_s_sprites_are_neither_drawn_nor_counted_as_culled() {
    let mut app = app();
    let world = app.world_mut();
    let sprite = Sprite::new(texture(), Vec2::splat(8.0));
    let at = |x: f32| Transform::at(Vec2::new(x, 0.0));
    world.spawn().with(at(1.0)).with(sprite);
    let ship = world.spawn().with(at(2.0)).with(sprite).with(BATTLE).id();
    let turret = Parent {
        offset: Vec2::new(1.0, 0.0),
        ..child_of(ship)
    };
    world.spawn().with(at(0.0)).with(sprite).with(turret);
    // Out of the view, in the battle too.
    world.spawn().with(at(9_000.0)).with(sprite).with(BATTLE);
    let culled = |app: &App| app.world().resource::<crate::glue::Culling>().culled;
    let all = [1.0, 2.0, 3.0].map(|x| Vec2::new(x, 0.0));
    run(&mut app, 1);
    assert_eq!((drawn(&app), culled(&app)), (all.to_vec(), 1));
    groups(&app).hide(BATTLE);
    run(&mut app, 1);
    assert_eq!((drawn(&app), culled(&app)), (vec![all[0]], 0));
    groups(&app).show(BATTLE);
    run(&mut app, 1);
    assert_eq!((drawn(&app), culled(&app)), (all.to_vec(), 1));
}

#[test]
fn a_stopped_group_s_sprites_are_drawn_where_they_stand_in_every_frame() {
    let mut app = app();
    let world = app.world_mut();
    world
        .spawn()
        .with(Transform::default())
        .with(Velocity(Vec2::new(60.0, 0.0)))
        .with(Sprite::new(texture(), Vec2::ONE))
        .with(BATTLE);
    run(&mut app, 3);
    groups(&app).stop(BATTLE);
    run(&mut app, 1);
    let stands = drawn(&app);
    assert!((stands[0].x - 3.0).abs() < 1e-4, "{stands:?}");
    for _ in 0..8 {
        // A third of a tick: two frames of three run no tick.
        app.update(TICK / 3, &[]);
        assert_eq!(drawn(&app), stands);
    }
}

#[test]
fn a_stopped_group_s_animators_stay_at_their_frames() {
    let mut app = app();
    let world = app.world_mut();
    let uv = |n: f32| Rect::new(Vec2::new(n, 0.0), Vec2::new(n + 1.0, 1.0));
    // 32 frames of a tick each, by their place in the texture.
    let frames = (0..32)
        .map(|n| ClipFrame::new(texture(), uv(n as f32), TICK))
        .collect();
    let clip = world
        .resource_mut::<Clips>()
        .add(Clip::new(frames, Playback::Loop));
    let mut spawn = |group: Group| {
        world
            .spawn()
            .with(Animator::new(clip))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(Facing::Left)
            .with(group)
            .id()
    };
    let (flag, ship) = (spawn(Group::MAIN), spawn(BATTLE));
    let elapsed = |app: &App| {
        let animators = app.world().read::<Animator>();
        [flag, ship].map(|entity| animators.get(entity).expect("it has one").elapsed())
    };
    run(&mut app, 2);
    let [before, _] = elapsed(&app);
    groups(&app).stop(BATTLE);
    run(&mut app, 3);
    let [went, stood] = elapsed(&app);
    assert_eq!(stood, before);
    assert!(went > before + TICK * 2, "{went:?}");
    groups(&app).start(BATTLE);
    run(&mut app, 1);
    let [_, goes_on] = elapsed(&app);
    let step = goes_on - before;
    assert!(step.abs_diff(TICK) < Duration::from_micros(1), "{step:?}");
}

// -- steady frames -----------------------------------------------------------------

/// With a group asleep, a steady frame allocates nothing: neither the
/// systems that look up groups, nor the timers and the stats put off.
#[cfg(feature = "dev")]
#[test]
fn a_steady_frame_with_a_group_asleep_allocates_nothing() {
    use nadir_core::time::Frame;
    use nadir_platform::{AllocCounts, thread_alloc_counts};
    use nadir_stats::{Caps, Modifier, Op, SourceId, StatDefs};

    use crate::{Stats, TimerKey, Timers};

    nadir_scene::reflect_struct! {
        /// A ship's timer.
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        struct Cooldown {
            ship: Option<Entity>,
        }
    }

    impl TimerKey for Cooldown {
        fn entity(&self) -> Option<Entity> {
            self.ship
        }
    }

    /// Each frame asks as a game's system does.
    fn ask(world: &World, _frame: &Frame) {
        let groups = EntityGroups::new(world);
        let transforms = world.read::<Transform>();
        let running = transforms
            .iter()
            .filter(|(ship, _)| groups.is_running(*ship));
        assert_eq!(running.count(), 200);
    }

    let mut defs = StatDefs::new();
    let speed = defs.stat("speed", Caps::NONE);
    let mut app = app()
        .add_stats(defs)
        .add_timers::<Cooldown>()
        .add_frame_system(nadir_ecs::FrameStage::Ui, "ask", ask);
    let world = app.world_mut();
    for index in 0..400u16 {
        let group = Group(index % 2);
        let at = Transform::at(Vec2::new(f32::from(index) * 5.0, 0.0));
        let stats = Stats::new(&world.resource());
        let ship = world
            .spawn()
            .with(at)
            .with(Velocity(Vec2::new(0.0, 30.0)))
            .with(Collider::trigger(circle(4.0)))
            .with(Steering::new(4.0))
            .with(Sprite::new(texture(), Vec2::ONE))
            .with(stats)
            .with(group)
            .id();
        let boost = Modifier::new(speed, Op::Flat, 1.0, SourceId(1));
        let mut timers = world.resource_mut::<Timers>();
        timers.schedule_every(7, Cooldown { ship: Some(ship) });
        let mut stats = world.write::<Stats>();
        let stats = stats.get_mut(ship).expect("it has stats");
        stats.add_for(100_000, boost, ship, &mut timers);
    }
    groups(&app).sleep(BATTLE);
    run(&mut app, 30);
    let before = thread_alloc_counts();
    run(&mut app, 30);
    let allocated = thread_alloc_counts().since(before);
    assert_eq!(allocated, AllocCounts::default());
}
