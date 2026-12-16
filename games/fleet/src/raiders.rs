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

//! The raiders' minds: each tick, each raider sets its helm, as the
//! player's keys set the player's, so that it flies and fires as the
//! player's ship does. It spirals in on the player's ship and circles it,
//! the way its [`Raider::orbit`] says; it keeps clear of the other raiders;
//! and it fires while the player's ship is in range, which its turret does
//! only with the ship in its sights.

use nadir::prelude::*;

use crate::flight::{Flight, Helm, heading, turn_toward};

/// How far from the player's ship a raider wishes to go straight round
/// it, in pixels: beyond, it turns in, and within, out. The ring it flies
/// settles wider, about 170 pixels from a ship that sits still, as its
/// speed carries it out.
pub(crate) const STANDOFF: f32 = 110.0;

/// How near the player's ship must be for a raider to fire, in pixels.
pub(crate) const FIRING_RANGE: f32 = 230.0;

/// How near two raiders come before each steers away from the other, in
/// pixels.
const CLEARANCE: f32 = 48.0;

nadir::scene::reflect_struct! {
    /// A raider, which `pilot_raiders` flies.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Raider {
        /// Which way it circles the player's ship once near: 1 clockwise
        /// on screen, -1 counterclockwise.
        pub(crate) orbit: f32,
    }
}

impl Component for Raider {}

/// Sets each raider's helm toward the player's ship: its wish is round the
/// ship, the way of its orbit, and in toward it from beyond [`STANDOFF`],
/// or out from within, in step with how far off the standoff it is, up to
/// twice the way round, and bent away from each raider within
/// [`CLEARANCE`]. It turns toward
/// its wish by as much of its turn rate as closes it this tick, thrusts in
/// full when it faces within about 37° of it and a little when it faces
/// within 90°, and fires within [`FIRING_RANGE`]. With no player's ship, it
/// drifts, and holds its fire.
pub(crate) fn pilot_raiders(world: &World, tick: &Tick) {
    let transforms = world.read::<Transform>();
    let target = world
        .read::<Player>()
        .entities()
        .first()
        .and_then(|&player| transforms.get(player))
        .map(|placed| placed.position);
    let raiders = world.read::<Raider>();
    let flights = world.read::<Flight>();
    let mut helms = world.write::<Helm>();
    for (raider, mind) in raiders.iter() {
        let (Some(placed), Some(flight), Some(helm)) = (
            transforms.get(raider),
            flights.get(raider),
            helms.get_mut(raider),
        ) else {
            continue;
        };
        let Some(target) = target else {
            *helm = Helm::default();
            continue;
        };
        let to = target - placed.position;
        let distance = to.length();
        let toward = to.normalize_or_zero();
        // Round the ship the way of its orbit, and in toward it by as much
        // as it is beyond the standoff, or out by as much as it is within:
        // so it spirals in from afar, and turns onto the ring before it
        // reaches it, rather than flying at the ship and turning too late.
        let radial = ((distance - STANDOFF) / STANDOFF).clamp(-2.0, 2.0);
        let mut wish = toward * radial + toward.perp() * mind.orbit;
        for &other in raiders.entities() {
            let Some(there) = transforms.get(other).filter(|_| other != raider) else {
                continue;
            };
            let away = placed.position - there.position;
            let apart = away.length();
            if apart < CLEARANCE && apart > 0.0 {
                wish += away * ((CLEARANCE - apart) / (CLEARANCE * apart));
            }
        }
        let wish = wish.normalize_or_zero();
        let facing = heading(placed.rotation);
        let step = flight.turn_rate * tick.dt;
        let along = facing.dot(wish);
        *helm = Helm {
            thrust: if along > 0.8 {
                1.0
            } else if along > 0.0 {
                0.3
            } else {
                0.0
            },
            turn: if step > 0.0 {
                turn_toward(facing, wish, step) / step
            } else {
                0.0
            },
            fire: distance < FIRING_RANGE,
            wish,
        };
    }
}
