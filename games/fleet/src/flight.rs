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

//! Flight: how a ship turns and thrusts. A [`Helm`] holds what its pilot
//! asks, the player's keys (`steer_player`) or a raider's mind
//! (`raiders.rs`), and [`fly`] turns and pushes the player's ship by it,
//! within its [`Flight`], which its stats give: a turn rate, a thrust, a
//! top speed and damping.
//! A raider flies by the engine's steering instead (`Steering`, ADR-0126),
//! within the same turn rate, thrust and top speed (`raiders::course`).
//! The engine's movement then moves each ship by its `Velocity`, with no
//! physics engine (ADR-0011). A ship faces its `Transform::rotation`,
//! which the engine turns its sprite, its hull and its children by
//! (ADR-0106).
//!
//! Every angle here turns through `Vec2::rotate`, whose sine and cosine are
//! nadir-core's own and give the same bits on every system, so that a
//! replay ends in the same world everywhere (ADR-0025, ADR-0106). The
//! platform's `atan2` is barred from the tick for the same reason, so a
//! ship or a turret turns toward a point by the cross product of where it
//! faces and where the point is ([`turn_toward`]).

use std::f32::consts::{PI, TAU};

use nadir::prelude::*;

use crate::Act;
use crate::tables::{StatIds, Tables};

/// The battle's arena, in world pixels round the origin: a ship that
/// reaches its edge stops there, along that axis.
pub(crate) const ARENA: Rect = Rect::new(Vec2::new(-1200.0, -800.0), Vec2::new(1200.0, 800.0));

/// The share of its thrust a ship has astern.
pub(crate) const ASTERN: f32 = 0.5;

/// How a ship flies, as its stats give it ([`Flight::of`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flight {
    /// How fast its engine speeds it up ahead, in pixels a second each
    /// second; astern, [`ASTERN`] of that.
    pub(crate) thrust: f32,
    /// How fast it turns, in radians a second.
    pub(crate) turn_rate: f32,
    /// The fastest it goes, in pixels a second.
    pub(crate) top_speed: f32,
    /// The share of its speed it loses each second, from 0 to 1.
    pub(crate) damping: f32,
}

impl Flight {
    /// How a ship of `stats` flies, the stats read by `ids`.
    pub(crate) fn of(stats: &Stats, ids: StatIds) -> Self {
        Self {
            thrust: stats.value(ids.thrust),
            turn_rate: stats.value(ids.turn_rate),
            top_speed: stats.value(ids.top_speed),
            damping: stats.value(ids.damping),
        }
    }
}

nadir::scene::reflect_struct! {
    /// What a ship's pilot asks of it this tick: the one control a ship
    /// has, which the player's keys and a raider's mind both write.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Helm {
        /// From -1, full astern, to 1, full ahead.
        pub(crate) thrust: f32,
        /// From -1, full to port (counterclockwise on screen), to 1, full
        /// to starboard (clockwise).
        pub(crate) turn: f32,
        /// Whether its turrets fire.
        pub(crate) fire: bool,
        /// Whether its beam fires, if it has one (`beam.rs`).
        pub(crate) beam: bool,
        /// Where its pilot wants it to face, a unit vector, or zero for no
        /// wish: a raider's. The player's keys turn the ship with none. The
        /// overlay of headings draws it.
        pub(crate) wish: Vec2,
    }
}

impl Component for Helm {}

/// The unit vector a ship turned by `rotation` faces: +X, turned clockwise
/// on screen, with nadir-core's sine and cosine (`Vec2::from_angle` uses
/// the platform's).
pub(crate) fn heading(rotation: f32) -> Vec2 {
    Vec2::new(1.0, 0.0).rotate(rotation)
}

/// `angle` brought within ±π by a turn, if it is less than a turn past:
/// for an angle a tick has turned by less than one.
pub(crate) fn wrap(angle: f32) -> f32 {
    if angle > PI {
        angle - TAU
    } else if angle < -PI {
        angle + TAU
    } else {
        angle
    }
}

/// How far to turn, in radians, clockwise on screen, from facing `facing`
/// toward `toward`, both unit vectors, by at most `step`.
///
/// Ahead of it, within `step`, it turns by the sine of the angle between
/// them, their cross product: within 0.2% of the angle below 0.1 radians,
/// so that each tick closes nearly all that is left, and the next the rest.
/// Behind it, it turns the whole step the shorter way, clockwise when the
/// point is dead astern.
pub(crate) fn turn_toward(facing: Vec2, toward: Vec2, step: f32) -> f32 {
    let sine = facing.perp_dot(toward);
    if facing.dot(toward) < 0.0 {
        if sine < 0.0 { -step } else { step }
    } else {
        sine.clamp(-step, step)
    }
}

/// One tick of a ship's flight, `dt` seconds: it turns by its helm, then
/// thrusts along its new heading, loses its damping's share of its speed,
/// and is held to its top speed; along an axis that would take it past the
/// arena's edge, it stops. Returns its new rotation and velocity.
pub(crate) fn step(
    flight: &Flight,
    helm: &Helm,
    position: Vec2,
    rotation: f32,
    velocity: Vec2,
    dt: f32,
) -> (f32, Vec2) {
    let rotation = wrap(rotation + helm.turn.clamp(-1.0, 1.0) * flight.turn_rate * dt);
    let thrust = helm.thrust.clamp(-1.0, 1.0);
    let push = if thrust < 0.0 {
        thrust * ASTERN
    } else {
        thrust
    };
    let mut velocity = velocity + heading(rotation) * (push * flight.thrust * dt);
    velocity *= 1.0 - (flight.damping * dt).min(1.0);
    let speed = velocity.length();
    if speed > flight.top_speed {
        velocity *= flight.top_speed / speed;
    }
    (rotation, hold_in_arena(position, velocity, dt))
}

/// `velocity`, of a ship at `position`, with each axis along which it
/// would take the ship past the arena's edge in `dt` seconds stopped.
pub(crate) fn hold_in_arena(position: Vec2, velocity: Vec2, dt: f32) -> Vec2 {
    let mut velocity = velocity;
    let next = position + velocity * dt;
    if (next.x < ARENA.min.x && velocity.x < 0.0) || (next.x > ARENA.max.x && velocity.x > 0.0) {
        velocity.x = 0.0;
    }
    if (next.y < ARENA.min.y && velocity.y < 0.0) || (next.y > ARENA.max.y && velocity.y > 0.0) {
        velocity.y = 0.0;
    }
    velocity
}

/// Which of the player's triggers were held as the battle went on after the
/// refit screen: such a one fires nothing until it is let go, as the press
/// that closed the screen can be a trigger too (the pad's `B` goes back
/// there, and fires the beam here). A resource.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Triggers {
    fire: bool,
    beam: bool,
}

impl Triggers {
    /// Holds both back until each is let go.
    pub(crate) fn hold_back(&mut self) {
        *self = Self {
            fire: true,
            beam: true,
        };
    }
}

/// Whether a trigger that is `pressed` fires: not while it is still
/// `held_back`, which ends as it is let go.
fn pulled(held_back: &mut bool, pressed: bool) -> bool {
    *held_back &= pressed;
    pressed && !*held_back
}

/// Sets the player's helm from the keys or the pad: ahead less astern, and
/// starboard less port, each from 0 to 1, so that a diagonal of the stick
/// or two keys at once give both in full; the turrets' fire; and the
/// beam's, each unless its trigger is held back ([`Triggers`]).
pub(crate) fn steer_player(world: &World, _tick: &Tick) {
    let actions = world.resource::<ActionState<Act>>();
    let mut triggers = world.resource_mut::<Triggers>();
    let thrust = actions.value(Act::Ahead) - actions.value(Act::Astern);
    let turn = actions.value(Act::Starboard) - actions.value(Act::Port);
    let fire = pulled(&mut triggers.fire, actions.pressed(Act::Fire));
    let beam = pulled(&mut triggers.beam, actions.pressed(Act::Beam));
    let players = world.read::<Player>();
    let mut helms = world.write::<Helm>();
    for &ship in players.entities() {
        if let Some(helm) = helms.get_mut(ship) {
            *helm = Helm {
                thrust,
                turn,
                fire,
                beam,
                wish: Vec2::ZERO,
            };
        }
    }
}

/// Flies each ship with a helm one tick ([`step`]): its rotation now, and
/// its velocity, which the engine's movement moves it by. A ship that
/// steers, a raider, is left to the engine's steering (`Steering`).
pub(crate) fn fly(world: &World, tick: &Tick) {
    let ids = world.resource::<Tables>().ids;
    let helms = world.read::<Helm>();
    let stats = world.read::<Stats>();
    let steered = world.read::<Steering>();
    let mut transforms = world.write::<Transform>();
    let mut velocities = world.write::<Velocity>();
    for (ship, helm) in helms.iter() {
        if steered.get(ship).is_some() {
            continue;
        }
        let (Some(stats), Some(transform), Some(velocity)) = (
            stats.get(ship),
            transforms.get_mut(ship),
            velocities.get_mut(ship),
        ) else {
            continue;
        };
        let (rotation, moved) = step(
            &Flight::of(stats, ids),
            helm,
            transform.position,
            transform.rotation,
            velocity.0,
            tick.dt,
        );
        transform.rotation = rotation;
        velocity.0 = moved;
    }
}

/// The overlay of headings in the debug drawing's window, F4 (feature
/// `dev`).
#[cfg(feature = "dev")]
pub(crate) const HEADINGS: &str = "headings";

/// Draws each ship's headings while F4's window shows the overlay of
/// headings (feature `dev`): where it faces, in white; where its pilot
/// wishes it faced, in green, for a raider; and its course, in yellow, a
/// quarter of a second of it. Each lasts until the next tick draws it again.
#[cfg(feature = "dev")]
pub(crate) fn draw_headings(world: &World, _tick: &Tick) {
    use nadir::{DebugDraw, DebugLifetime};

    const LENGTH: f32 = 24.0;
    let mut draw = world.resource_mut::<DebugDraw>();
    let Some(mut pen) = draw.pen(HEADINGS) else {
        return;
    };
    pen.lifetime(DebugLifetime::Ticks(1));
    let transforms = world.read::<Transform>();
    let velocities = world.read::<Velocity>();
    for (ship, helm) in world.read::<Helm>().iter() {
        let Some(transform) = transforms.get(ship) else {
            continue;
        };
        let at = transform.position;
        pen.arrow(
            at,
            at + heading(transform.rotation) * LENGTH,
            Color::rgb(240, 240, 240),
        );
        if helm.wish != Vec2::ZERO {
            pen.arrow(at, at + helm.wish * LENGTH, Color::rgb(120, 255, 120));
        }
        if let Some(velocity) = velocities.get(ship) {
            pen.line(at, at + velocity.0 * 0.25, Color::rgb(255, 220, 80));
        }
    }
}

#[cfg(test)]
mod tests {
    use nadir::stats::{Modifier, Op, SourceId};

    use super::*;
    use crate::battle::Opening;
    use crate::tests::{battle, player};

    const DT: f32 = 1.0 / 60.0;

    /// The flight of the player's ship as it starts.
    fn ship() -> Flight {
        Flight {
            thrust: 260.0,
            turn_rate: 3.2,
            top_speed: 170.0,
            damping: 0.6,
        }
    }

    fn helm(thrust: f32, turn: f32) -> Helm {
        Helm {
            thrust,
            turn,
            ..Helm::default()
        }
    }

    #[test]
    fn a_ship_flies_as_its_stats_say() {
        let app = battle(Opening::Quiet);
        let ids = app.world().resource::<Tables>().ids;
        let stats = app.world().read::<Stats>();
        let stats = stats.get(player(&app)).expect("the ship's stats");
        assert_eq!(Flight::of(stats, ids), ship());
        // Whatever changes them: the thrust's skill counts 40 more by its
        // quarter too.
        let mut stats = stats.clone();
        for (stat, more) in [
            (ids.thrust, 40.0),
            (ids.turn_rate, 0.5),
            (ids.top_speed, 30.0),
            (ids.damping, 0.25),
        ] {
            let storm = SourceId(999);
            stats.0.add(Modifier::new(stat, Op::Flat, more, storm));
        }
        let changed = Flight {
            thrust: 310.0,
            turn_rate: 3.7,
            top_speed: 200.0,
            damping: 0.85,
        };
        assert_eq!(Flight::of(&stats, ids), changed);
    }

    #[test]
    fn a_ship_turns_by_its_rate_each_tick_and_no_faster() {
        let (rotation, velocity) = step(&ship(), &helm(0.0, 1.0), Vec2::ZERO, 0.0, Vec2::ZERO, DT);
        assert_eq!(rotation, 3.2 * DT);
        assert_eq!(velocity, Vec2::ZERO);
        let (rotation, _) = step(&ship(), &helm(0.0, -5.0), Vec2::ZERO, 0.5, Vec2::ZERO, DT);
        assert_eq!(rotation, 0.5 - 3.2 * DT, "a helm past -1 is held to it");
        let (rotation, _) = step(&ship(), &helm(0.0, 0.5), Vec2::ZERO, 0.0, Vec2::ZERO, DT);
        assert_eq!(rotation, 0.5 * 3.2 * DT);
    }

    #[test]
    fn a_turn_past_half_a_turn_wraps_to_the_other_side() {
        let (rotation, _) = step(&ship(), &helm(0.0, 1.0), Vec2::ZERO, 3.13, Vec2::ZERO, DT);
        assert_eq!(rotation, 3.13 + 3.2 * DT - TAU);
        assert!((-PI..=PI).contains(&rotation), "{rotation}");
        assert_eq!(wrap(-3.2), -3.2 + TAU);
        assert_eq!(wrap(PI), PI);
        assert_eq!(wrap(-1.0), -1.0);
    }

    #[test]
    fn thrust_pushes_along_the_new_heading_less_damping_and_half_astern() {
        let flight = ship();
        let (_, ahead) = step(&flight, &helm(1.0, 0.0), Vec2::ZERO, 0.0, Vec2::ZERO, DT);
        let kept = 1.0 - 0.6 * DT;
        assert_eq!(ahead, Vec2::new(260.0 * DT * kept, 0.0));
        let (_, astern) = step(&flight, &helm(-1.0, 0.0), Vec2::ZERO, 0.0, Vec2::ZERO, DT);
        assert_eq!(astern, Vec2::new(-130.0 * DT * kept, 0.0));
        // Turned a quarter turn clockwise, it faces +Y, down the screen.
        let (rotation, down) = step(
            &flight,
            &helm(1.0, 0.0),
            Vec2::ZERO,
            PI / 2.0,
            Vec2::ZERO,
            DT,
        );
        assert_eq!(rotation, PI / 2.0);
        assert!(down.x.abs() < 1e-6 && down.y > 4.2, "{down:?}");
    }

    #[test]
    fn full_thrust_reaches_the_top_speed_and_never_passes_it() {
        let flight = ship();
        let (mut rotation, mut velocity) = (0.0, Vec2::ZERO);
        let mut fastest = 0.0f32;
        for _ in 0..600 {
            (rotation, velocity) =
                step(&flight, &helm(1.0, 0.3), Vec2::ZERO, rotation, velocity, DT);
            fastest = fastest.max(velocity.length());
        }
        assert!(fastest <= 170.0 * (1.0 + 1e-6), "{fastest}");
        assert!(fastest > 169.0, "{fastest}");
    }

    #[test]
    fn with_no_thrust_a_ship_drifts_to_a_stop_by_its_damping() {
        let mut velocity = Vec2::new(100.0, 0.0);
        for _ in 0..60 {
            velocity = step(&ship(), &Helm::default(), Vec2::ZERO, 0.0, velocity, DT).1;
        }
        let kept = (1.0f32 - 0.6 * DT).powi(60);
        assert!((velocity.x - 100.0 * kept).abs() < 1e-3, "{velocity:?}");
        assert_eq!(velocity.y, 0.0);
    }

    #[test]
    fn a_ship_stops_at_the_arenas_edge_along_that_axis_alone() {
        let edge = Vec2::new(ARENA.max.x - 1.0, 0.0);
        let (_, velocity) = step(
            &ship(),
            &Helm::default(),
            edge,
            0.0,
            Vec2::new(120.0, -60.0),
            DT,
        );
        assert_eq!(velocity.x, 0.0);
        assert!(velocity.y < 0.0, "it still slides along the edge");
        // Away from the edge, it goes.
        let (_, back) = step(
            &ship(),
            &Helm::default(),
            edge,
            0.0,
            Vec2::new(-120.0, 0.0),
            DT,
        );
        assert!(back.x < 0.0);
        let top = Vec2::new(0.0, ARENA.min.y + 0.5);
        let (_, held) = step(
            &ship(),
            &Helm::default(),
            top,
            0.0,
            Vec2::new(0.0, -90.0),
            DT,
        );
        assert_eq!(held, Vec2::ZERO);
        // And at the other two edges.
        let left = Vec2::new(ARENA.min.x + 0.5, 0.0);
        let (_, stopped) = step(
            &ship(),
            &Helm::default(),
            left,
            0.0,
            Vec2::new(-90.0, 40.0),
            DT,
        );
        assert_eq!(stopped.x, 0.0);
        assert!(stopped.y > 0.0, "it still slides along the edge");
        let bottom = Vec2::new(0.0, ARENA.max.y - 0.5);
        let (_, held) = step(
            &ship(),
            &Helm::default(),
            bottom,
            0.0,
            Vec2::new(0.0, 90.0),
            DT,
        );
        assert_eq!(held, Vec2::ZERO);
    }

    #[test]
    fn turning_toward_a_point_closes_on_it_without_overshooting() {
        let step_size = 0.1;
        // Ahead and within a step: by its sine.
        let toward = heading(0.05);
        let turn = turn_toward(heading(0.0), toward, step_size);
        assert!((turn - 0.05).abs() < 1e-4, "{turn}");
        // Ahead and farther: a whole step, either way.
        assert_eq!(
            turn_toward(heading(0.0), heading(1.0), step_size),
            step_size
        );
        assert_eq!(
            turn_toward(heading(0.0), heading(-1.0), step_size),
            -step_size
        );
        // Behind: a whole step, the shorter way, clockwise when dead astern.
        assert_eq!(
            turn_toward(heading(0.0), heading(2.5), step_size),
            step_size
        );
        assert_eq!(
            turn_toward(heading(0.0), heading(-2.5), step_size),
            -step_size
        );
        assert_eq!(
            turn_toward(heading(0.0), Vec2::new(-1.0, 0.0), step_size),
            step_size
        );
        // Turning by it, tick after tick, settles within a thousandth.
        let mut angle = -2.0;
        for _ in 0..40 {
            angle += turn_toward(heading(angle), toward, step_size);
        }
        assert!((angle - 0.05).abs() < 1e-3, "{angle}");
    }
}
