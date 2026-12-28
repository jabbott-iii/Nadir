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

//! Beams: a ship's second weapon, a line of light from its nose that hurts
//! what it touches each tick, held for up to a second, then cooling for a
//! few (the user's choice, 2026-12-17: the player's ship has one).
//!
//! A [`Beam`] is a ship's: the player's has the one its nose slot holds
//! (`loadout.rs`), or none. While its ship's helm holds it
//! (`Helm::beam`: Shift, the right mouse button or the pad's `B`), and it
//! is not cooling, `fire_beam` casts a segment from the ship's nose, the
//! point of that name on its sprite ([`Beam::from`]), along its heading, as
//! far as [`Beam::reach`], against the foes' shields and hulls, as a shot's
//! (`Foes::strike`), and stops at what it meets first, which takes
//! [`Beam::damage`] that tick ([`ShieldHit`], [`Hit`]). After
//! [`Beam::most`] ticks of firing, or once it is let go, it cools for
//! [`Beam::cooldown`] ticks, which a timer of the engine's counts
//! ([`Cooled`]; `Timers`, ADR-0121).
//!
//! It is drawn as a strip of the beam's texture, repeated along it and
//! scrolling outward, from the nose to where it stopped ([`draw_beams`]).

use nadir::prelude::*;
use nadir::render::{StripDraw, StripFill, StripPoint};

use crate::art::Art;
use crate::battle::drawn;
use crate::flight::{Helm, heading};
use crate::raiders::Raider;
use crate::shields::Shield;
use crate::weapons::{Foes, Hit, SHOT_LAYER, ShieldHit, Side, Struck, Weapon, ships_of};

/// How wide a beam is drawn, in pixels, and its color.
const WIDTH: f32 = 5.0;
const COLOR: Color = Color::rgb(150, 235, 255);

/// How long the beam's texture is along it, in pixels, and how many
/// lengths of it scroll outward a second: a whole number, so that the
/// scroll wraps each second without a jump.
const TILE: f32 = 16.0;
const SCROLL: f32 = 8.0;

nadir::scene::reflect_struct! {
    /// A ship's beam, as the item in its nose slot gives it.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Beam {
        /// Where it starts, in its ship's own pixels: the ship's nose.
        pub(crate) from: Vec2,
        /// How far it reaches from its ship's nose, in pixels.
        pub(crate) reach: f32,
        /// What it takes off the shield or the hull it touches, each tick.
        pub(crate) damage: f32,
        /// The most ticks it fires at once.
        pub(crate) most: u32,
        /// The ticks it cools for after it fires, before it may fire again.
        pub(crate) cooldown: u32,
        /// The ticks it has fired since it last cooled: 0 while it is off.
        pub(crate) fired: u32,
        /// Whether it is cooling, until its [`Cooled`] fires.
        pub(crate) cooling: bool,
        /// How far it reached from the nose this tick, in pixels: to what
        /// it met, or its reach; 0 if it did not fire.
        pub(crate) length: f32,
    }
}

impl Component for Beam {}

nadir::scene::reflect_struct! {
    /// The timer of a beam that cools: when it fires, the beam may fire
    /// again. It names the beam's ship, so that a ship broken up drops its
    /// timer (`TimerKey::entity`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Cooled {
        /// The ship.
        pub(crate) ship: Option<Entity>,
    }
}

impl TimerKey for Cooled {
    fn entity(&self) -> Option<Entity> {
        self.ship
    }
}

/// Each beam whose [`Cooled`] fired this tick may fire again.
pub(crate) fn cool_beams(world: &World, _tick: &Tick) {
    let fired = world.resource::<Events<TimerFired<Cooled>>>();
    let mut beams = world.write::<Beam>();
    for fired in fired.tick_events() {
        if let Some(beam) = fired.key.ship.and_then(|ship| beams.get_mut(ship)) {
            beam.cooling = false;
        }
    }
}

/// Fires each beam its ship's helm holds, unless it is cooling: it reaches
/// from its ship's nose along its heading to the first of the foes'
/// shields and hulls it meets, or its reach, and sends a [`ShieldHit`] or
/// a [`Hit`] of its damage for what it met. Once it has fired
/// [`Beam::most`] ticks, or its helm lets it go after it fired, it cools
/// ([`Cooled`]). It runs after the engine's movement, as `fly_shots` does,
/// and before `take_hits`.
pub(crate) fn fire_beam(world: &World, _tick: &Tick) {
    let collisions = world.resource::<Collisions>();
    let mut timers = world.resource_mut::<Timers>();
    let mut hits = world.resource_mut::<Events<Hit>>();
    let mut blocked = world.resource_mut::<Events<ShieldHit>>();
    let players = world.read::<Player>();
    let raiders = world.read::<Raider>();
    let shields = world.read::<Shield>();
    let helms = world.read::<Helm>();
    let transforms = world.read::<Transform>();
    let mut beams = world.write::<Beam>();
    for (ship, beam) in beams.iter_mut() {
        beam.length = 0.0;
        if beam.cooling {
            continue;
        }
        let held = helms.get(ship).is_some_and(|helm| helm.beam);
        let firing = held && beam.fired < beam.most;
        let Some(placed) = transforms.get(ship).copied().filter(|_| firing) else {
            if beam.fired > 0 {
                beam.fired = 0;
                beam.cooling = true;
                timers.schedule_in(u64::from(beam.cooldown), Cooled { ship: Some(ship) });
            }
            continue;
        };
        beam.fired += 1;
        let side = if players.get(ship).is_some() {
            Side::Player
        } else {
            Side::Raiders
        };
        let from = placed.position + beam.from.rotate(placed.rotation);
        let to = from + heading(placed.rotation) * beam.reach;
        let foe = side.foe();
        let foes = Foes {
            ships: ships_of(foe, players.entities(), raiders.entities()),
            layer: foe.layer(),
            shield: |ship| shields.get(ship).copied(),
            place: |ship| transforms.get(ship).copied(),
        };
        let struck = foes.strike(world, &collisions, from, to);
        beam.length = beam.reach * struck.map_or(1.0, Struck::t);
        match struck {
            Some(Struck::Shield { ship, point, .. }) => blocked.send(ShieldHit {
                ship,
                point,
                damage: beam.damage,
                heading: placed.rotation,
                weapon: Weapon::Beam,
            }),
            Some(Struck::Hull {
                ship,
                part,
                point,
                local,
                ..
            }) => hits.send(Hit {
                ship,
                part,
                point,
                local,
                damage: beam.damage,
                heading: placed.rotation,
                weapon: Weapon::Beam,
            }),
            Some(Struck::Other { .. }) | None => {}
        }
    }
}

/// Draws each beam that fired in the last tick, from its ship's nose,
/// where this frame draws the ship, as far as it reached: a strip of the
/// beam's texture, drawn added over the hulls, repeated each [`TILE`]
/// pixels along it and scrolling outward with the simulation's time, so
/// that it stands still while the game is paused.
pub(crate) fn draw_beams(world: &World, frame: &Frame) {
    let art = world.resource::<Art>();
    let beams = world.read::<Beam>();
    let mut out = world.resource_mut::<RenderFrame>();
    // The fraction of a second is enough: the scroll is a whole number of
    // lengths a second.
    let scroll = -SCROLL * out.time.subsec_micros() as f32 / 1e6;
    let mut draw = StripDraw::new(art.beam.texture);
    draw.uv = art.beam.uv;
    draw.fill = StripFill::Repeat;
    draw.layer = SHOT_LAYER;
    draw.sort = SortMode::Fixed(0);
    draw.blend = SpriteBlend::Additive;
    for (ship, beam) in beams.iter() {
        if beam.length <= 0.0 {
            continue;
        }
        let Some(placed) = drawn(world, ship, frame.alpha) else {
            continue;
        };
        let from = placed.position + beam.from.rotate(placed.rotation);
        let to = from + heading(placed.rotation) * beam.length;
        let points = [
            StripPoint::new(from, WIDTH, COLOR, scroll),
            StripPoint::new(to, WIDTH, COLOR, scroll + beam.length / TILE),
        ];
        out.strips.push(draw, &points);
    }
}
