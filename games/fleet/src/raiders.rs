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

//! The raiders' minds. Each tick, each raider works out the velocity it
//! wants, holds it to what its flight allows ([`course`]), and asks the
//! engine's steering for it (`Steering`, ADR-0126), which turns it aside
//! from the other ships and writes its `Velocity`. Its hull turns toward
//! its course at its turn rate, and it fires as the player's ship does,
//! through its helm, which its turret does only with the player's ship in
//! its sights.
//!
//! - **In formation** (the user's choice, 2026-12-17): a wave comes in a V
//!   (`battle.rs`). Its leader heads for the player's ship at [`CRUISE`],
//!   leading it as it moves (`pursue`); each of the others keeps its slot
//!   in the V, behind the leader and to its side ([`v_slot`]): it goes at
//!   the leader's velocity, and closes on its slot (`arrive`).
//! - **Breaking off:** the wave breaks once its leader comes within
//!   [`ENGAGE`] of the player's ship, once one of the wave is hit
//!   (`break_formation`), or once its leader is gone. Then each raider
//!   circles the player's ship at [`RING`], the way its [`Way`] says
//!   (`orbit`), spiraling in from afar.
//! - **Keeping clear:** the engine's steering turns each raider's velocity
//!   aside from the hulls near it, the other raiders' and the player's
//!   ship's, which replaced the raiders' own push away from each other
//!   (M15.6's note).
//!
//! With no player's ship, a raider slows to a stop where it is, and holds
//! its fire.

use nadir::collision::{Arrival, Turn, arrive, orbit, pursue};
use nadir::prelude::*;

use crate::flight::{Flight, Helm, heading, hold_in_arena, turn_toward, wrap};
use crate::tables::Tables;
use crate::weapons::{Hit, ShieldHit};

/// How fast a wave's leader flies in formation, in pixels a second: slower
/// than a raider's top speed, so that the others can catch up to their
/// slots.
pub(crate) const CRUISE: f32 = 90.0;

/// How near the player's ship a wave's leader comes before the wave breaks
/// off to circle it, in pixels.
pub(crate) const ENGAGE: f32 = 260.0;

/// How far from the player's ship a raider circles, in pixels, once its
/// wave has broken off.
pub(crate) const RING: f32 = 150.0;

/// How near the player's ship must be for a raider to fire, in pixels.
pub(crate) const FIRING_RANGE: f32 = 230.0;

/// How far behind the one before each rank of the V is, and how far to
/// the side, in pixels.
pub(crate) const SLOT_BACK: f32 = 30.0;
pub(crate) const SLOT_SIDE: f32 = 32.0;

/// How fast a raider closes on its slot in the V, on top of its leader's
/// velocity, in pixels a second, and how near it slows and stops.
const CATCH_UP: f32 = 60.0;
const SLOTTING: Arrival = Arrival::new(45.0, 1.0);

/// The radius of the circle round a raider that its steering keeps clear of
/// other hulls, in pixels: past its own hull, 18.4 pixels at its farthest.
pub(crate) const CLEARANCE: f32 = 19.0;

nadir::scene::reflect_enum! {
    /// Which way a raider circles the player's ship.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Way {
        /// Clockwise on screen.
        #[default]
        Clockwise,
        /// Counterclockwise on screen.
        Counterclockwise,
    }
}

impl Way {
    /// The way round for `orbit`.
    fn turn(self) -> Turn {
        match self {
            Self::Clockwise => Turn::Clockwise,
            Self::Counterclockwise => Turn::Counterclockwise,
        }
    }
}

nadir::scene::reflect_struct! {
    /// A raider, which `pilot_raiders` flies. One spawned alone circles the
    /// player's ship clockwise, in no formation.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Raider {
        /// Which way it circles the player's ship.
        pub(crate) way: Way,
        /// Its wave's leader, which it follows in formation; `None` for the
        /// leader itself.
        pub(crate) leader: Option<Entity>,
        /// Its slot in the V, in its leader's own pixels: behind it is -X.
        pub(crate) slot: Vec2,
        /// Whether it still holds formation.
        pub(crate) formed: bool,
    }
}

impl Component for Raider {}

/// The `k`th raider's slot in a wave's V, in the leader's own pixels: the
/// leader's own place, (0, 0), for the first; then, rank by rank, one to
/// port (-Y) and one to starboard (+Y), each rank [`SLOT_BACK`] behind the
/// one before and [`SLOT_SIDE`] farther out.
pub(crate) fn v_slot(k: u32) -> Vec2 {
    if k == 0 {
        return Vec2::ZERO;
    }
    let rank = k.div_ceil(2) as f32;
    let side = if k % 2 == 1 { -1.0 } else { 1.0 };
    Vec2::new(-SLOT_BACK * rank, side * SLOT_SIDE * rank)
}

/// The velocity a raider asks its steering for, `dt` seconds on: `wanted`,
/// held to `flight`'s top speed, reached from `velocity` as far as its
/// flight allows in a tick. Its course turns toward `wanted` by at most its
/// turn rate ([`turn_toward`]), and its speed changes toward `wanted`'s by
/// at most its thrust. A raider at rest sets out the way it faces,
/// `facing`, a unit vector. So the steering is asked for what a ship could
/// do, and a raider sweeps round as it turns, rather than turning on the
/// spot.
pub(crate) fn course(flight: &Flight, velocity: Vec2, facing: Vec2, wanted: Vec2, dt: f32) -> Vec2 {
    let mut target = wanted.length();
    if !target.is_finite() {
        return Vec2::ZERO;
    }
    let mut toward = Vec2::ZERO;
    if target > 0.0 {
        toward = wanted / target;
        target = target.min(flight.top_speed);
    }
    let speed = velocity.length();
    let way = if speed > 0.0 {
        velocity / speed
    } else {
        facing
    };
    let way = if toward == Vec2::ZERO {
        way
    } else {
        way.rotate(turn_toward(way, toward, flight.turn_rate * dt))
    };
    let step = flight.thrust * dt;
    way * (speed + (target - speed).clamp(-step, step))
}

/// Breaks each wave whose leader is gone or within [`ENGAGE`] of the
/// player's ship, before the raiders are flown: each of its raiders stops
/// holding formation.
fn break_off(world: &World, ship: Option<Vec2>) {
    let transforms = world.read::<Transform>();
    let mut raiders = world.write::<Raider>();
    for k in 0..raiders.len() {
        let raider = raiders.entities()[k];
        let Some(&mind) = raiders.get(raider).filter(|mind| mind.formed) else {
            continue;
        };
        let leader = mind.leader.unwrap_or(raider);
        let led = raiders.get(leader).is_some_and(|it| it.formed);
        let near = match (ship, transforms.get(leader)) {
            (Some(ship), Some(placed)) => placed.position.distance(ship) < ENGAGE,
            _ => false,
        };
        if (!led || near)
            && let Some(mind) = raiders.get_mut(raider)
        {
            mind.formed = false;
        }
    }
}

/// Flies each raider a tick: breaks the waves that are near the player's
/// ship or have lost their leader; then works out the velocity each
/// wants, in formation or circling, holds it to its flight ([`course`])
/// and inside the arena, and gives it to its steering; turns its hull
/// toward it by its turn rate; and sets its helm: its thrust as its share
/// of its top speed, which its flame shows, its fire while the player's
/// ship is within [`FIRING_RANGE`], and its wish, the way it wants to go,
/// which the overlay of headings draws.
pub(crate) fn pilot_raiders(world: &World, tick: &Tick) {
    let target = {
        let transforms = world.read::<Transform>();
        let velocities = world.read::<Velocity>();
        let players = world.read::<Player>();
        players.entities().first().and_then(|&ship| {
            let velocity = velocities.get(ship).map_or(Vec2::ZERO, |it| it.0);
            Some((transforms.get(ship)?.position, velocity))
        })
    };
    break_off(world, target.map(|(at, _)| at));
    let ids = world.resource::<Tables>().ids;
    let raiders = world.read::<Raider>();
    let stats = world.read::<Stats>();
    let velocities = world.read::<Velocity>();
    let mut transforms = world.write::<Transform>();
    let mut steerings = world.write::<Steering>();
    let mut helms = world.write::<Helm>();
    for (raider, mind) in raiders.iter() {
        let (Some(&placed), Some(stats)) = (transforms.get(raider), stats.get(raider)) else {
            continue;
        };
        let flight = Flight::of(stats, ids);
        let velocity = velocities.get(raider).map_or(Vec2::ZERO, |it| it.0);
        let position = placed.position;
        let wanted = match target {
            None => Vec2::ZERO,
            Some((ship, _)) if !mind.formed => {
                orbit(position, ship, RING, flight.top_speed, mind.way.turn())
            }
            Some((ship, ship_velocity)) => match mind.leader {
                None => pursue(position, CRUISE, ship, ship_velocity),
                Some(leader) => {
                    let lead = transforms.get(leader).copied().unwrap_or(placed);
                    let lead_velocity = velocities.get(leader).map_or(Vec2::ZERO, |it| it.0);
                    let slot = lead.position + mind.slot.rotate(lead.rotation);
                    lead_velocity + arrive(position, slot, CATCH_UP, SLOTTING)
                }
            },
        };
        let facing = heading(placed.rotation);
        let desired = course(&flight, velocity, facing, wanted, tick.dt);
        let desired = hold_in_arena(position, desired, tick.dt);
        let step = flight.turn_rate * tick.dt;
        let way = desired.normalize_or_zero();
        let turn = if way == Vec2::ZERO {
            0.0
        } else {
            turn_toward(facing, way, step)
        };
        if let Some(transform) = transforms.get_mut(raider) {
            transform.rotation = wrap(placed.rotation + turn);
        }
        if let Some(steering) = steerings.get_mut(raider) {
            steering.desired = desired;
        }
        if let Some(helm) = helms.get_mut(raider) {
            let in_range = |&(ship, _): &(Vec2, Vec2)| position.distance(ship) < FIRING_RANGE;
            *helm = Helm {
                thrust: if flight.top_speed > 0.0 {
                    (desired.length() / flight.top_speed).min(1.0)
                } else {
                    0.0
                },
                turn: if step > 0.0 { turn / step } else { 0.0 },
                fire: target.as_ref().is_some_and(in_range),
                beam: false,
                wish: wanted.normalize_or_zero(),
            };
        }
    }
}

/// Breaks the formation of each wave one of whose raiders was hit this
/// tick, on its shield or its hull: every raider of it, its leader too,
/// stops holding formation. It runs after the hits are sent.
pub(crate) fn break_formation(world: &World, _tick: &Tick) {
    let hull_hits = world.resource::<Events<Hit>>();
    let shield_hits = world.resource::<Events<ShieldHit>>();
    let hit = hull_hits.tick_events().iter().map(|hit| hit.ship);
    let struck = hit.chain(shield_hits.tick_events().iter().map(|hit| hit.ship));
    let mut raiders = world.write::<Raider>();
    for ship in struck {
        let Some(wave) = raiders
            .get(ship)
            .filter(|mind| mind.formed)
            .map(|mind| mind.leader.unwrap_or(ship))
        else {
            continue;
        };
        for (raider, mind) in raiders.iter_mut() {
            if raider == wave || mind.leader == Some(wave) {
                mind.formed = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A raider's flight, as the game's tables give it.
    const FLIGHT: Flight = Flight {
        thrust: 200.0,
        turn_rate: 2.4,
        top_speed: 130.0,
        damping: 0.6,
    };

    const DT: f32 = 1.0 / 60.0;

    /// A tick's change of speed at full thrust: its thrust over a tick.
    const STEP: f32 = FLIGHT.thrust * DT;

    #[test]
    fn the_v_puts_each_rank_behind_the_last_one_to_port_then_one_to_starboard() {
        let slots: Vec<Vec2> = (0..6).map(v_slot).collect();
        let wanted = [
            Vec2::ZERO,
            Vec2::new(-30.0, -32.0),
            Vec2::new(-30.0, 32.0),
            Vec2::new(-60.0, -64.0),
            Vec2::new(-60.0, 64.0),
            Vec2::new(-90.0, -96.0),
        ];
        assert_eq!(slots, wanted);
    }

    #[test]
    fn a_raider_at_rest_sets_out_the_way_it_faces_turning_by_its_rate() {
        let set_out = course(
            &FLIGHT,
            Vec2::ZERO,
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 100.0),
            DT,
        );
        let turned = Vec2::new(0.04f32.cos(), 0.04f32.sin()) * STEP;
        assert!(set_out.approx_eq(turned, 1e-5), "{set_out:?}");
        // Wanting nothing, it stays at rest.
        let still = course(&FLIGHT, Vec2::ZERO, Vec2::new(1.0, 0.0), Vec2::ZERO, DT);
        assert_eq!(still, Vec2::ZERO);
    }

    #[test]
    fn a_raiders_course_turns_by_its_rate_at_the_speed_it_has() {
        // Wanting to go up, at its speed: turned up by 0.04, no faster.
        let up = course(
            &FLIGHT,
            Vec2::new(100.0, 0.0),
            Vec2::ZERO,
            Vec2::new(0.0, -100.0),
            DT,
        );
        let turned = Vec2::new(0.04f32.cos(), -(0.04f32.sin())) * 100.0;
        assert!(up.approx_eq(turned, 1e-3), "{up:?}");
    }

    #[test]
    fn a_raiders_speed_changes_by_its_thrust_up_to_its_top_speed() {
        let ahead = Vec2::new(1.0, 0.0);
        let at =
            |speed: f32, wanted: f32| course(&FLIGHT, ahead * speed, ahead, ahead * wanted, DT).x;
        // Held to its top speed.
        assert_eq!(at(130.0, 500.0), 130.0);
        assert_eq!(at(150.0, 500.0), 150.0 - STEP);
        // A step at most, and no further than it wants.
        assert_eq!(at(100.0, 0.0), 100.0 - STEP);
        assert_eq!(at(100.0, 101.0), 101.0);
        assert_eq!(at(0.0, 50.0), STEP);
    }

    #[test]
    fn a_wish_that_is_not_a_number_stops_a_raider() {
        let ahead = Vec2::new(1.0, 0.0);
        for wanted in [Vec2::new(f32::NAN, 0.0), Vec2::new(f32::INFINITY, 1.0)] {
            assert_eq!(course(&FLIGHT, ahead * 50.0, ahead, wanted, DT), Vec2::ZERO);
        }
    }
}
