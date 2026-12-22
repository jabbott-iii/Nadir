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

//! Steering in an app: ships that pass head on through `App::update`,
//! neighbors predicted by the velocity they want, dead ones left out, the
//! danger zones, a desired velocity of zero, the pause, the same hashes on
//! every run and with any number of workers, and steady ticks that allocate
//! nothing.

use std::time::Duration;

use nadir_collision::{Arrival, Shape, arrive, orbit};
use nadir_core::Pcg32;
use nadir_scene::{GameState, StateMachine};

use super::*;
use crate::{App, Config, Workers, world_hash};

/// A tick, as the app's clock counts it.
const TICK: Duration = Duration::from_nanos(16_666_667);

/// How far two circles may overlap and still count as apart.
const SLACK: f32 = 1e-3;

/// Where a ship heads, as a component of the tests' own.
#[derive(Clone, Copy, Debug)]
struct Goal(Vec2);

impl Component for Goal {}

/// The tests' AI: each ship with a [`Goal`] arrives there at 100 px/s.
fn head_for_goals(world: &World, _tick: &Tick) {
    let goals = world.read::<Goal>();
    let transforms = world.read::<Transform>();
    for (entity, steering) in world.write::<Steering>().iter_mut() {
        if let (Some(goal), Some(transform)) = (goals.get(entity), transforms.get(entity)) {
            steering.desired = arrive(transform.position, goal.0, 100.0, Arrival::new(7.0, 0.5));
        }
    }
}

/// An app whose ships head for their goals.
fn app() -> App {
    let mut app = App::new(Config::default()).add_fixed_system(
        nadir_ecs::FixedStage::Gameplay,
        "head_for_goals",
        head_for_goals,
    );
    app.world_mut().register::<Goal>();
    app
}

/// A ship of 8 px at `from`, heading for `goal`. Its collider collides
/// with nothing, so that only steering keeps the ships apart.
fn ship(app: &mut App, from: Vec2, goal: Vec2) -> Entity {
    let mut collider = Collider::solid(Shape::Circle { radius: 8.0 });
    collider.0.mask = LayerMask::NONE;
    app.world_mut()
        .spawn()
        .with(Transform::at(from))
        .with(collider)
        .with(Steering::new(8.0))
        .with(Goal(goal))
        .id()
}

fn position(app: &App, entity: Entity) -> Vec2 {
    app.world()
        .read::<Transform>()
        .get(entity)
        .expect("a transform")
        .position
}

fn velocity(app: &App, entity: Entity) -> Option<Vec2> {
    app.world()
        .read::<Velocity>()
        .get(entity)
        .map(|velocity| velocity.0)
}

#[test]
fn two_ships_head_on_pass_without_overlapping_and_arrive() {
    let mut app = app();
    let left = ship(&mut app, Vec2::ZERO, Vec2::new(300.0, 0.0));
    let right = ship(&mut app, Vec2::new(300.0, 2.0), Vec2::new(0.0, 2.0));
    let mut room = f32::INFINITY;
    let mut dodged = 0.0_f32;
    for _ in 0..400 {
        app.update(TICK, &[]);
        let (a, b) = (position(&app, left), position(&app, right));
        room = room.min(a.distance(b) - 16.0);
        dodged = dodged.max(a.y.abs());
    }
    assert!(room >= -SLACK, "{room}");
    assert!(dodged > 4.0, "{dodged}: they went round each other");
    assert!(position(&app, left).distance(Vec2::new(300.0, 0.0)) <= 0.5);
    assert!(position(&app, right).distance(Vec2::new(0.0, 2.0)) <= 0.5);
    // There, they stand still.
    assert_eq!(velocity(&app, left), Some(Vec2::ZERO));
}

#[test]
fn the_same_ships_give_the_same_hashes_every_run() {
    let run = || {
        let mut app = app();
        for index in 0..8 {
            let angle = index as f32 * std::f32::consts::TAU / 8.0;
            let at = Vec2::new(120.0, 0.0).rotate(angle);
            ship(&mut app, at, -at);
        }
        (0..300)
            .map(|_| {
                app.update(TICK, &[]);
                world_hash(app.world())
            })
            .collect::<Vec<u64>>()
    };
    let first = run();
    assert_eq!(run(), first);
    // The ships moved: the hash changed along the way.
    assert_ne!(first[10], first[200]);
}

/// An app of two ships at rest 40 px apart, `a` left of `b`, after one
/// update, so that the collision world holds them; the tests then set
/// their components and run `nadir::steering` by hand.
fn two_at_rest() -> (App, Entity, Entity) {
    let mut app = App::new(Config::default());
    let mut spawn = |at: Vec2| {
        app.world_mut()
            .spawn()
            .with(Transform::at(at))
            .with(Collider::solid(Shape::Circle { radius: 8.0 }))
            .with(Steering::new(8.0))
            .id()
    };
    let (a, b) = (spawn(Vec2::ZERO), spawn(Vec2::new(40.0, 0.0)));
    app.update(TICK, &[]);
    (app, a, b)
}

fn set(app: &App, entity: Entity, desired: Vec2, velocity: Vec2) {
    let world = app.world();
    world
        .write::<Steering>()
        .get_mut(entity)
        .expect("steering")
        .desired = desired;
    world.write::<Velocity>().insert(entity, Velocity(velocity));
}

fn steer(app: &App) {
    steering(
        app.world(),
        &Tick {
            index: 1,
            dt: 1.0 / 60.0,
        },
    );
}

#[test]
fn a_neighbor_that_steers_is_predicted_by_the_velocity_it_wants() {
    let (app, a, b) = two_at_rest();
    let east = Vec2::new(100.0, 0.0);
    // It came at `a` last tick, but now wants to go away as fast: `a`
    // goes straight on.
    set(&app, a, east, east);
    set(&app, b, east, -east);
    steer(&app);
    assert_eq!(velocity(&app, a), Some(east));
    // One that does not steer moves on at its velocity: `a` dodges it.
    let (app, a, b) = two_at_rest();
    set(&app, a, east, east);
    set(&app, b, east, -east);
    app.world().write::<Steering>().remove(b);
    steer(&app);
    let dodge = velocity(&app, a).expect("a velocity");
    assert!(dodge.y > 0.0, "{dodge:?}: it keeps right");
    assert_eq!(velocity(&app, b), Some(-east), "not steered");
}

#[test]
fn a_ship_goes_on_round_the_side_it_already_turns_to() {
    let east = Vec2::new(100.0, 0.0);
    for side in [1.0, -1.0] {
        let (app, a, b) = two_at_rest();
        app.world().write::<Steering>().remove(b);
        set_velocity(&app, b, -east);
        set(&app, a, east, Vec2::new(70.0, 70.0 * side));
        steer(&app);
        let dodge = velocity(&app, a).expect("a velocity");
        assert!(dodge.y * side > 0.0, "{dodge:?}, turning to {side}");
    }
}

#[test]
fn a_neighbor_despawned_since_the_last_tick_is_not_avoided() {
    let (mut app, a, b) = two_at_rest();
    let east = Vec2::new(100.0, 0.0);
    set(&app, a, east, east);
    app.world().write::<Steering>().remove(b);
    set_velocity(&app, b, -east);
    app.world_mut().despawn(b);
    steer(&app);
    assert_eq!(velocity(&app, a), Some(east));
}

fn set_velocity(app: &App, entity: Entity, velocity: Vec2) {
    app.world()
        .write::<Velocity>()
        .insert(entity, Velocity(velocity));
}

#[test]
fn a_ship_s_own_hull_is_not_in_its_way() {
    // A ship with a tail 12 px behind its middle, and another coming head
    // on. Were its tail its neighbor, every turn would meet it at once,
    // and the ship would not dodge.
    let mut app = App::new(Config::default());
    let mut tail = Collider::solid(Shape::Circle { radius: 6.0 });
    tail.0.offset = Vec2::new(-12.0, 0.0);
    let ship = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::ZERO))
        .with(Collider::solid(Shape::Circle { radius: 8.0 }))
        .with(crate::Hull::new([tail]))
        .with(Steering::new(8.0))
        .id();
    let other = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(40.0, 0.0)))
        .with(Collider::solid(Shape::Circle { radius: 8.0 }))
        .id();
    app.update(TICK, &[]);
    let east = Vec2::new(100.0, 0.0);
    set(&app, ship, east, east);
    set_velocity(&app, other, -east);
    steer(&app);
    let dodge = velocity(&app, ship).expect("a velocity");
    assert!(dodge.y > 0.0, "{dodge:?}");
}

#[test]
fn a_ship_alone_goes_as_it_wants_and_its_own_collider_is_not_in_its_way() {
    let (mut app, a, b) = two_at_rest();
    app.world_mut().despawn(b);
    let north_east = Vec2::new(30.0, -40.0);
    set(&app, a, north_east, Vec2::ZERO);
    steer(&app);
    assert_eq!(velocity(&app, a), Some(north_east));
}

#[test]
fn a_ship_gets_a_velocity_and_one_that_wants_none_stops() {
    let mut app = App::new(Config::default());
    let mut steering = Steering::new(4.0);
    steering.desired = Vec2::new(0.0, 60.0);
    let moving = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::ZERO))
        .with(steering)
        .id();
    let stopping = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::new(500.0, 0.0)))
        .with(Velocity(Vec2::new(50.0, 0.0)))
        .with(Steering::new(4.0))
        .id();
    // With no transform, it is left alone.
    let lost = app.world_mut().spawn().with(steering).id();
    app.update(TICK, &[]);
    assert_eq!(velocity(&app, moving), Some(Vec2::new(0.0, 60.0)));
    assert_eq!(position(&app, moving), Vec2::new(0.0, 1.0));
    assert_eq!(velocity(&app, stopping), Some(Vec2::ZERO));
    assert_eq!(position(&app, stopping), Vec2::new(500.0, 0.0));
    assert_eq!(velocity(&app, lost), None);
}

#[test]
fn paused_nothing_steers() {
    let mut app = App::new(Config::default());
    let mut steering = Steering::new(4.0);
    steering.desired = Vec2::new(0.0, 60.0);
    let entity = app
        .world_mut()
        .spawn()
        .with(Transform::at(Vec2::ZERO))
        .with(steering)
        .id();
    app.world_mut()
        .insert_resource(StateMachine::new(GameState::Paused));
    for _ in 0..3 {
        app.update(TICK, &[]);
    }
    assert_eq!(velocity(&app, entity), None);
    assert_eq!(position(&app, entity), Vec2::ZERO);
}

#[test]
fn danger_zones_turn_a_ship_aside_and_the_engine_leaves_them_be() {
    let run = |dangers: &[Danger]| {
        let mut app = app();
        let entity = ship(&mut app, Vec2::ZERO, Vec2::new(300.0, 0.0));
        for &danger in dangers {
            app.world().resource_mut::<Dangers>().add(danger);
        }
        let mut stray = 0.0_f32;
        let mut room = f32::INFINITY;
        for _ in 0..400 {
            app.update(TICK, &[]);
            let at = position(&app, entity);
            stray = stray.max(at.y.abs());
            for danger in dangers {
                room = room.min(at.distance(danger.center) - danger.radius - 8.0);
            }
        }
        assert_eq!(app.world().resource::<Dangers>().as_slice(), dangers);
        assert!(position(&app, entity).distance(Vec2::new(300.0, 0.0)) <= 0.5);
        (stray, room)
    };
    let bomb = Danger::new(Vec2::new(150.0, 4.0), 30.0, 1.0);
    let (stray, room) = run(&[bomb]);
    assert!(stray > 30.0 && room >= -SLACK, "{stray}, {room}");
    // One on a layer the ships do not heed is not avoided.
    let elsewhere = Danger {
        layer: LayerMask::NONE,
        ..bomb
    };
    assert_eq!(run(&[elsewhere]).0, 0.0);
    assert_eq!(run(&[]).0, 0.0);
}

#[test]
fn dangers_are_added_kept_in_order_retained_and_cleared() {
    let mut dangers = Dangers::new();
    assert_eq!(dangers, Dangers::default());
    let zone = |x: f32| Danger::new(Vec2::new(x, 0.0), 10.0, 1.0);
    for x in [1.0, 2.0, 3.0] {
        dangers.add(zone(x));
    }
    assert_eq!(dangers.as_slice(), [zone(1.0), zone(2.0), zone(3.0)]);
    dangers.retain(|danger| danger.center.x != 2.0);
    assert_eq!(dangers.as_slice(), [zone(1.0), zone(3.0)]);
    dangers.clear();
    assert!(dangers.as_slice().is_empty());
}

#[test]
fn a_ship_steers_from_its_collider_s_center() {
    let transform = Transform::at(Vec2::new(10.0, 20.0));
    let mut collider = Collider::solid(Shape::Circle { radius: 4.0 });
    collider.0.offset = Vec2::new(0.0, -6.0);
    assert_eq!(center(&transform, Some(&collider)), Vec2::new(10.0, 14.0));
    assert_eq!(center(&transform, None), Vec2::new(10.0, 20.0));
    assert_eq!(
        Steering::new(5.0),
        Steering {
            desired: Vec2::ZERO,
            radius: 5.0,
            mask: LayerMask::ALL,
            horizon: nadir_collision::DEFAULT_HORIZON,
        }
    );
}

/// An app with `workers` workers and a crowd in which `steering` ships
/// steer: among them ships that only drift, rocks that stand still, and
/// hulls of two parts, two danger zones, and, after one update, ships
/// despawned since the collision world was built.
fn crowd(workers: usize, steering: usize) -> App {
    let mut app = App::new(Config {
        threads: Workers::Count(workers),
        ..Config::default()
    });
    let mut rng = Pcg32::new(0x6372_6f77, 0);
    let side = 20.0 * (steering as f32).sqrt();
    let mut anywhere = move || Vec2::new(rng.range(0.0..side), rng.range(0.0..side));
    let circle = Shape::Circle { radius: 5.0 };
    let mut gone = Vec::new();
    for index in 0..steering {
        let world = app.world_mut();
        let (at, desired) = (anywhere(), (anywhere() - anywhere()).normalize_or_zero());
        let ship = Steering {
            desired: desired * 90.0,
            ..Steering::new(6.0)
        };
        let spawned = world.spawn().with(Transform::at(at)).with(ship);
        if index % 3 == 0 {
            let part = |x| {
                Collider(nadir_collision::Collider {
                    offset: Vec2::new(x, 0.0),
                    ..nadir_collision::Collider::solid(circle)
                })
            };
            spawned.with(crate::Hull::new([part(-3.0), part(3.0)]));
        } else {
            spawned.with(Collider::solid(circle));
        }
        let drift = Velocity((anywhere() - anywhere()) * 0.5);
        let other = world
            .spawn()
            .with(Transform::at(anywhere()))
            .with(Collider::solid(circle));
        match index % 6 {
            0 | 1 => {
                other.with(drift);
            }
            2 => gone.push(other.with(drift).id()),
            _ => {}
        }
    }
    let mut dangers = app.world().resource_mut::<Dangers>();
    dangers.add(Danger::new(Vec2::splat(side * 0.3), side * 0.1, 2.0));
    dangers.add(Danger::new(Vec2::splat(side * 0.7), side * 0.1, 1.0));
    drop(dangers);
    app.update(TICK, &[]);
    for entity in gone {
        app.world_mut().despawn(entity);
    }
    app
}

/// The velocity of every entity that has one, to the bit.
fn velocities(app: &App) -> Vec<(Entity, [u32; 2])> {
    let velocities = app.world().read::<Velocity>();
    let bits = |velocity: &Velocity| [velocity.0.x.to_bits(), velocity.0.y.to_bits()];
    velocities
        .iter()
        .map(|(entity, velocity)| (entity, bits(velocity)))
        .collect()
}

/// Whether the workers have shared a tick of the app's steering since its
/// first, which has no collision world yet, and so no colliders to copy.
fn shared(app: &App) -> bool {
    let scratch = app.world().resource::<SteeringScratch>();
    !scratch.seen.expected.is_empty()
}

#[test]
fn workers_choose_the_velocities_that_one_thread_chooses() {
    let alone = crowd(0, 300);
    let before = velocities(&alone);
    steer(&alone);
    let chosen = velocities(&alone);
    assert!(!shared(&alone));
    // Many turned aside, so the choices are worth comparing.
    let wanted = alone.world().read::<Steering>();
    let turned = wanted.iter().filter(|&(entity, steering)| {
        velocity(&alone, entity).is_some_and(|velocity| velocity != steering.desired)
    });
    assert!(turned.count() > 100);
    assert_ne!(chosen, before);
    for workers in [1, 4] {
        let app = crowd(workers, 300);
        assert_eq!(velocities(&app), before, "{workers} workers, a tick");
        steer(&app);
        assert!(shared(&app));
        assert_eq!(velocities(&app), chosen, "{workers} workers");
    }
}

#[test]
fn a_few_ships_do_not_wake_the_workers() {
    for (ships, wakes) in [(LEAST_SHARED - 1, false), (LEAST_SHARED, true)] {
        let app = crowd(2, ships);
        steer(&app);
        assert_eq!(shared(&app), wakes, "{ships} ships");
    }
}

#[test]
fn a_shared_tick_heeds_the_dangers_of_that_tick_alone() {
    let (app, alone) = (crowd(2, 200), crowd(0, 200));
    let mut last = Vec::new();
    // More zones, then none.
    for zones in [5, 0] {
        for app in [&app, &alone] {
            let mut dangers = app.world().resource_mut::<Dangers>();
            dangers.clear();
            for zone in 0..zones {
                dangers.add(Danger::new(Vec2::splat(zone as f32 * 60.0), 40.0, 3.0));
            }
            drop(dangers);
            steer(app);
        }
        assert_eq!(velocities(&app), velocities(&alone), "{zones} zones");
        assert_ne!(velocities(&app), last);
        last = velocities(&app);
    }
}

/// Under `dev`, which counts allocations.
#[cfg(feature = "dev")]
#[test]
fn a_steady_tick_of_steering_allocates_nothing() {
    /// Each ship circles the middle, round the others.
    fn circle(world: &World, _tick: &Tick) {
        let transforms = world.read::<Transform>();
        for (entity, steering) in world.write::<Steering>().iter_mut() {
            if let Some(transform) = transforms.get(entity) {
                let around = orbit(
                    transform.position,
                    Vec2::ZERO,
                    150.0,
                    100.0,
                    nadir_collision::Turn::Clockwise,
                );
                steering.desired = around;
            }
        }
    }
    let mut app = App::new(Config::default()).add_fixed_system(
        nadir_ecs::FixedStage::Gameplay,
        "circle",
        circle,
    );
    app.world_mut().register::<Goal>();
    for index in 0..40 {
        let angle = index as f32 * std::f32::consts::TAU / 40.0;
        let at = Vec2::new(100.0 + index as f32 * 3.0, 0.0).rotate(angle);
        ship(&mut app, at, Vec2::ZERO);
    }
    app.world()
        .resource_mut::<Dangers>()
        .add(Danger::new(Vec2::new(150.0, 0.0), 20.0, 1.0));
    // Long enough for the collision world's hash to have met every cell
    // the ships cross: it grows once, between ticks 30 and 60, with or
    // without steering.
    for _ in 0..120 {
        app.update(TICK, &[]);
    }
    let start = nadir_platform::thread_alloc_counts();
    for _ in 0..30 {
        app.update(TICK, &[]);
    }
    let allocated = nadir_platform::thread_alloc_counts().since(start);
    assert_eq!(allocated, nadir_platform::AllocCounts::default());
}
