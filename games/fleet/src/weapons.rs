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

//! Weapons: turrets, the shots they fire, and what a shot or a beam does to
//! the shield or the hull it meets.
//!
//! - A [`Turret`] is a child of its ship (`Parent`), so it goes and turns
//!   with it; `aim_and_fire` turns it, within its ship, toward the nearest
//!   foe in its reach, and fires while its ship's helm says to. Then it
//!   cools for its cooldown, which a timer of the engine's counts
//!   ([`Reload`]; `Timers`, ADR-0121).
//! - A [`Shot`] has a sprite, drawn added (`SpriteBlend::Additive`), and no
//!   collider: `fly_shots` casts a segment along each tick of its flight
//!   against the foes' shields (`shields.rs`) and the collision world,
//!   where the engine keeps each ship's hull, its convex parts turned with
//!   it (ADR-0117). So a shot meets a shield's arc, or a hull's outline,
//!   not a circle round it, and passes through the notches between its
//!   parts. It counts against the sprites' budget, not the colliders'
//!   (`docs/space-fleet-games.md`, Part 2).
//! - A shot or a beam (`beam.rs`) that meets a shield sends a
//!   [`ShieldHit`]; one that meets a hull, a [`Hit`], with the part it met
//!   and the point in the ship's own coordinates. `take_hits` takes each
//!   off the shield's points or the ship's [`Integrity`], with a burst of
//!   particles and a sound, and breaks up a ship with nothing left, in an
//!   explosion of particles.

use std::f32::consts::PI;

use nadir::collision::Obstacle;
use nadir::prelude::*;

use crate::art::Art;
use crate::flight::{Helm, heading, turn_toward, wrap};
use crate::raiders::Raider;
use crate::shields::{self, Shield};

/// The collision layers' names, bit by bit: the player's hull's, then the
/// raiders'. The debug drawing of the colliders (`dev`) shows them.
pub(crate) const LAYERS: [&str; 2] = ["Player", "Raiders"];

/// How long a shot flies before it fades out, in ticks.
pub(crate) const SHOT_TICKS: u32 = 50;

/// How far ahead of a turret's pivot its barrel ends, in pixels.
const BARREL: f32 = 7.0;

/// How near to its foe a turret that fires only in its sights must point:
/// the sine of the angle between, about 4.6°.
const SIGHTS: f32 = 0.08;

/// Each how many ticks a beam's touch bursts into particles: a beam meets
/// what it touches every tick, and a burst each tick would hide it.
pub(crate) const BEAM_SPARKS: u64 = 4;

/// The sprite layers: stars, then flames and trails, hulls, turrets, shots
/// and beams, shields, and the particles of hits and explosions. Each
/// effect drawn added has a layer of its own, as a batch breaks where the
/// blend changes. The last is the marks' of the map, which its view alone
/// shows (`hud.rs`).
pub(crate) const STAR_LAYER: u8 = 0;
pub(crate) const FLAME_LAYER: u8 = 1;
pub(crate) const HULL_LAYER: u8 = 2;
pub(crate) const TURRET_LAYER: u8 = 3;
pub(crate) const SHOT_LAYER: u8 = 4;
pub(crate) const SHIELD_LAYER: u8 = 5;
/// The particles' layer, which the emitter files in `data/particles/` give
/// themselves: the tests check it.
#[cfg(test)]
pub(crate) const SPARK_LAYER: u8 = 6;
pub(crate) const MAP_LAYER: u8 = 7;

nadir::scene::reflect_enum! {
    /// Whose a turret or a shot is.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) enum Side {
        #[default]
        Player,
        Raiders,
    }
}

impl Side {
    /// The collision layer of this side's hulls: bit 0 for the player's,
    /// 1 for the raiders', as [`LAYERS`] names them.
    pub(crate) fn layer(self) -> LayerMask {
        match self {
            Self::Player => LayerMask::bit(0),
            Self::Raiders => LayerMask::bit(1),
        }
    }

    /// The side it fights.
    pub(crate) fn foe(self) -> Self {
        match self {
            Self::Player => Self::Raiders,
            Self::Raiders => Self::Player,
        }
    }
}

nadir::scene::reflect_struct! {
    /// A turret on a ship, a child of it: it turns within the ship toward
    /// the nearest foe in its reach, and fires while its ship's helm says.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Turret {
        /// Whose it is.
        pub(crate) side: Side,
        /// How far it looks for a foe, in pixels from its pivot.
        pub(crate) reach: f32,
        /// How fast it turns within its ship, in radians a second.
        pub(crate) turn_rate: f32,
        /// The ticks from one shot to the next.
        pub(crate) cooldown: u32,
        /// Whether it waits for its [`Reload`] before it may fire again.
        pub(crate) cooling: bool,
        /// How fast its shots fly, in pixels a second, on top of its ship's
        /// velocity.
        pub(crate) shot_speed: f32,
        /// What each shot takes off a hull's integrity.
        pub(crate) damage: f32,
        /// Whether it fires only with its foe in its sights, as the
        /// raiders' do; the player's fire where they point.
        pub(crate) sighted_only: bool,
    }
}

impl Component for Turret {}

nadir::scene::reflect_struct! {
    /// The timer of a turret that cools: when it fires, the turret may fire
    /// again. It names its turret, so that a turret broken up with its ship
    /// drops its timer (`TimerKey::entity`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Reload {
        /// The turret.
        pub(crate) turret: Option<Entity>,
    }
}

impl TimerKey for Reload {
    fn entity(&self) -> Option<Entity> {
        self.turret
    }
}

nadir::scene::reflect_struct! {
    /// A shot in flight, which `fly_shots` moves and casts.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Shot {
        /// Whose it is: it meets only its foes' shields and hulls.
        pub(crate) side: Side,
        /// Its velocity, in pixels a second.
        pub(crate) velocity: Vec2,
        /// The ticks it has left.
        pub(crate) ticks: u32,
        /// What it takes off the shield or the hull it meets.
        pub(crate) damage: f32,
    }
}

impl Component for Shot {}

nadir::scene::reflect_struct! {
    /// What a ship can take before it breaks up: whole, what its stat
    /// `integrity` says (`StatIds::integrity`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Integrity {
        /// What is left: at 0 or below, it breaks up.
        pub(crate) points: f32,
    }
}

impl Component for Integrity {}

nadir::scene::reflect_struct! {
    /// A ship's engine flame, a child of it, which burns as bright as its
    /// ship's thrust ahead, and leaves its ship's trail (`Trail`).
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Flame;
}

impl Component for Flame {}

/// What dealt a hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weapon {
    /// A turret's shot: each hit bursts into particles, with a sound.
    Shot,
    /// A beam, which meets what it touches each tick: it bursts into
    /// particles each [`BEAM_SPARKS`] ticks, silently.
    Beam,
}

/// A shot or a beam meeting a ship's hull: an event of the tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hit {
    /// The ship.
    pub(crate) ship: Entity,
    /// The part of its hull it met: `Hull::parts()[part - 1]`.
    pub(crate) part: u32,
    /// Where, in world pixels.
    pub(crate) point: Vec2,
    /// Where, in the ship's own pixels: from its middle, its nose to +X, as
    /// its hull's parts give their points. An armor grid would take it.
    pub(crate) local: Vec2,
    /// What it takes off the ship's integrity.
    pub(crate) damage: f32,
    /// The way it came, in radians clockwise from +X: its sparks fly back
    /// the other way.
    pub(crate) heading: f32,
    /// What dealt it.
    pub(crate) weapon: Weapon,
}

/// A shot or a beam meeting a ship's shield, before its hull: an event of
/// the tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ShieldHit {
    /// The ship whose shield it met.
    pub(crate) ship: Entity,
    /// Where, in world pixels: on the shield's arc.
    pub(crate) point: Vec2,
    /// What it takes off the shield's points.
    pub(crate) damage: f32,
    /// The way it came, in radians clockwise from +X.
    pub(crate) heading: f32,
    /// What dealt it.
    pub(crate) weapon: Weapon,
}

/// What a segment cast from a weapon meets first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Struck {
    /// A foe's shield, `t` of the way along, at `point`.
    Shield { ship: Entity, point: Vec2, t: f32 },
    /// A foe's hull part, `t` of the way along, at `point`: `local` in the
    /// ship's own pixels.
    Hull {
        ship: Entity,
        part: u32,
        point: Vec2,
        local: Vec2,
        t: f32,
    },
    /// Something else in the collision world, or a hull whose ship is gone,
    /// at `point`, `t` of the way along: it stops there, and hits nothing.
    Other { point: Vec2, t: f32 },
}

impl Struck {
    /// Where along the segment it is met, from 0 to 1.
    pub(crate) fn t(self) -> f32 {
        match self {
            Self::Shield { t, .. } | Self::Hull { t, .. } | Self::Other { t, .. } => t,
        }
    }

    /// Where it is met, in world pixels.
    pub(crate) fn point(self) -> Vec2 {
        match self {
            Self::Shield { point, .. } | Self::Hull { point, .. } | Self::Other { point, .. } => {
                point
            }
        }
    }
}

/// The ships of `side`: the player's, or the raiders.
pub(crate) fn ships_of<'a>(
    side: Side,
    players: &'a [Entity],
    raiders: &'a [Entity],
) -> &'a [Entity] {
    match side {
        Side::Player => players,
        Side::Raiders => raiders,
    }
}

/// A side's foes, as a weapon of the side meets them: their ships, their
/// shields and where each ship is, as the tick left it.
pub(crate) struct Foes<'a, S, P> {
    /// The foes' ships.
    pub(crate) ships: &'a [Entity],
    /// The collision layer of their hulls.
    pub(crate) layer: LayerMask,
    /// A ship's shield, if it has one.
    pub(crate) shield: S,
    /// Where a ship is.
    pub(crate) place: P,
}

impl<S, P> Foes<'_, S, P>
where
    S: Fn(Entity) -> Option<Shield>,
    P: Fn(Entity) -> Option<Transform>,
{
    /// What the segment from `from` to `to` meets first of the foes'
    /// shields that are up ([`shields::meets`]) and of the solids of the
    /// collision world on their layer, their hulls among them; a shield as
    /// near as a hull first. `None` if it meets nothing.
    pub(crate) fn strike(
        &self,
        world: &World,
        collisions: &Collisions,
        from: Vec2,
        to: Vec2,
    ) -> Option<Struck> {
        let hit = collisions.world().segment(from, to, self.layer, None);
        let mut first = hit.map(|hit| {
            let (point, t) = (hit.point, hit.t);
            let Obstacle::Collider(index) = hit.obstacle else {
                return Struck::Other { point, t };
            };
            let ship = collisions.entity(index);
            match (self.place)(ship).filter(|_| world.is_alive(ship)) {
                Some(placed) => Struck::Hull {
                    ship,
                    part: collisions.part(index),
                    point,
                    local: (point - placed.position).rotate(-placed.rotation),
                    t,
                },
                None => Struck::Other { point, t },
            }
        });
        for &ship in self.ships {
            let (Some(shield), Some(placed)) = ((self.shield)(ship), (self.place)(ship)) else {
                continue;
            };
            let Some(t) = shields::meets(&shield, placed.position, placed.rotation, from, to)
            else {
                continue;
            };
            if first.is_none_or(|met| t <= met.t()) {
                let point = from + (to - from) * t;
                first = Some(Struck::Shield { ship, point, t });
            }
        }
        first
    }
}

/// The position of the nearest of `foes` within `reach` of `from`, if any:
/// the first of two as near.
fn nearest(foes: impl IntoIterator<Item = Vec2>, from: Vec2, reach: f32) -> Option<Vec2> {
    let mut best: Option<(f32, Vec2)> = None;
    for at in foes {
        let distance = from.distance_squared(at);
        if distance <= reach * reach && best.is_none_or(|(near, _)| distance < near) {
            best = Some((distance, at));
        }
    }
    best.map(|(_, at)| at)
}

/// Moves each shot along this tick of its flight, unless a segment cast
/// along it meets a foe's shield or hull first ([`Foes::strike`]): then it
/// sends a [`ShieldHit`] or a [`Hit`], and goes. A shot whose ticks run
/// out goes too. It runs after the engine's movement, so the hulls are
/// where this tick left them, turned as they are, and before `take_hits`,
/// so a shield takes every shot that reaches it this tick.
pub(crate) fn fly_shots(world: &World, tick: &Tick) {
    let collisions = world.resource::<Collisions>();
    let mut hits = world.resource_mut::<Events<Hit>>();
    let mut blocked = world.resource_mut::<Events<ShieldHit>>();
    let players = world.read::<Player>();
    let raiders = world.read::<Raider>();
    let shields = world.read::<Shield>();
    let mut shots = world.write::<Shot>();
    let mut transforms = world.write::<Transform>();
    let mut commands = world.commands();
    for (entity, shot) in shots.iter_mut() {
        let Some(&Transform {
            position: from,
            rotation,
        }) = transforms.get(entity)
        else {
            continue;
        };
        let to = from + shot.velocity * tick.dt;
        let foe = shot.side.foe();
        let foes = Foes {
            ships: ships_of(foe, players.entities(), raiders.entities()),
            layer: foe.layer(),
            shield: |ship| shields.get(ship).copied(),
            place: |ship| transforms.get(ship).copied(),
        };
        let struck = foes.strike(world, &collisions, from, to);
        let Some(struck) = struck else {
            shot.ticks = shot.ticks.saturating_sub(1);
            if shot.ticks == 0 {
                commands.despawn(entity);
            }
            if let Some(transform) = transforms.get_mut(entity) {
                transform.position = to;
            }
            continue;
        };
        commands.despawn(entity);
        if let Some(transform) = transforms.get_mut(entity) {
            transform.position = struck.point();
        }
        match struck {
            Struck::Shield { ship, point, .. } => blocked.send(ShieldHit {
                ship,
                point,
                damage: shot.damage,
                heading: rotation,
                weapon: Weapon::Shot,
            }),
            Struck::Hull {
                ship,
                part,
                point,
                local,
                ..
            } => hits.send(Hit {
                ship,
                part,
                point,
                local,
                damage: shot.damage,
                heading: rotation,
                weapon: Weapon::Shot,
            }),
            Struck::Other { .. } => {}
        }
    }
}

/// Takes each of the tick's hits off what it met: a [`ShieldHit`] off the
/// shield's points ([`shields::take`]), and a [`Hit`] off its ship's
/// integrity, each with a burst of particles back the way it came, and a
/// sound for a shot's. A ship with no integrity left breaks up: it and its
/// children go, in an explosion and a boom. A ship already broken up this
/// tick takes no more.
pub(crate) fn take_hits(world: &World, _tick: &Tick) {
    let art = *world.resource::<Art>();
    let shield_hits = world.resource::<Events<ShieldHit>>();
    let hull_hits = world.resource::<Events<Hit>>();
    let mut broken = Vec::new();
    {
        let mut timers = world.resource_mut::<Timers>();
        let mut particles = world.resource_mut::<Particles>();
        let clock = timers.tick();
        let mut shields = world.write::<Shield>();
        let mut integrity = world.write::<Integrity>();
        for hit in shield_hits.tick_events() {
            if shows(hit.weapon, clock) {
                particles.burst(art.shield_hit, hit.point, wrap(hit.heading + PI));
            }
            if hit.weapon == Weapon::Shot {
                play(world, art.hit_sound, hit.point, 0.4);
            }
            if let Some(shield) = shields.get_mut(hit.ship) {
                shields::take(shield, hit.ship, hit.damage, &mut timers);
            }
        }
        for hit in hull_hits.tick_events() {
            if shows(hit.weapon, clock) {
                particles.burst(art.spark, hit.point, wrap(hit.heading + PI));
            }
            if hit.weapon == Weapon::Shot {
                play(world, art.hit_sound, hit.point, 0.5);
            }
            let Some(ship) = integrity.get_mut(hit.ship) else {
                continue;
            };
            if ship.points <= 0.0 {
                continue;
            }
            ship.points -= hit.damage;
            if ship.points <= 0.0 {
                broken.push(hit.ship);
            }
        }
    }
    for ship in broken {
        break_up(world, &art, ship);
    }
}

/// Whether a hit by `weapon` in the tick `clock` of the timers bursts into
/// particles: each of a shot's, and a beam's each [`BEAM_SPARKS`] ticks.
fn shows(weapon: Weapon, clock: u64) -> bool {
    match weapon {
        Weapon::Shot => true,
        Weapon::Beam => clock.is_multiple_of(BEAM_SPARKS),
    }
}

/// Despawns `ship` and its children, in an explosion of fire and embers
/// all round it, and a boom.
fn break_up(world: &World, art: &Art, ship: Entity) {
    let Some(at) = world
        .read::<Transform>()
        .get(ship)
        .map(|placed| placed.position)
    else {
        return;
    };
    let mut commands = world.commands();
    commands.despawn(ship);
    for (child, parent) in world.read::<Parent>().iter() {
        if parent.entity == ship {
            commands.despawn(child);
        }
    }
    let mut particles = world.resource_mut::<Particles>();
    particles.burst(art.explosion, at, 0.0);
    particles.burst(art.debris, at, 0.0);
    play(world, art.boom_sound, at, 0.8);
}

/// Plays `sound` at `at`, at `volume`, if it loaded.
fn play(world: &World, sound: Option<Handle<Sound>>, at: Vec2, volume: f32) {
    if let Some(sound) = sound {
        let params = PlayParams {
            volume,
            ..PlayParams::default()
        };
        let assets = world.resource::<AssetServer>();
        world
            .resource::<Audio>()
            .play_at(&assets, sound, at, params);
    }
}

/// The way to point a turret whose shots leave at `speed` on top of
/// `carried`, its ship's velocity, so that they fly along `toward`, a unit
/// vector: turned against the part of its ship's velocity across
/// `toward`, which the shots carry. `toward` itself if they are too slow
/// to make up for it.
pub(crate) fn allow_for(carried: Vec2, toward: Vec2, speed: f32) -> Vec2 {
    let across = carried - toward * carried.dot(toward);
    let along = speed * speed - across.length_squared();
    if speed <= 0.0 || along <= 0.0 {
        return toward;
    }
    (toward * along.sqrt() - across) * (1.0 / speed)
}

/// Each turret's [`Reload`] that fired this tick: it may fire again.
pub(crate) fn reload(world: &World, _tick: &Tick) {
    let fired = world.resource::<Events<TimerFired<Reload>>>();
    let mut turrets = world.write::<Turret>();
    for fired in fired.tick_events() {
        if let Some(turret) = fired.key.turret.and_then(|turret| turrets.get_mut(turret)) {
            turret.cooling = false;
        }
    }
}

/// Turns each turret within its ship toward the nearest foe in its reach,
/// allowing for its ship's velocity, which its shots carry ([`allow_for`]),
/// or back to its ship's heading with none, by at most its turn rate; then,
/// unless it is cooling, fires a shot from its barrel's end while its
/// ship's helm says to, if its foe is in its sights or it need not be, and
/// cools for its cooldown ([`Reload`]). It runs after the engine's movement
/// and its children's offsets, and places each turret from where its ship
/// is now, so a shot leaves the barrel where it is drawn.
pub(crate) fn aim_and_fire(world: &World, tick: &Tick) {
    let art = *world.resource::<Art>();
    let mut timers = world.resource_mut::<Timers>();
    let players = world.read::<Player>();
    let raiders = world.read::<Raider>();
    let transforms = world.read::<Transform>();
    let helms = world.read::<Helm>();
    let velocities = world.read::<Velocity>();
    let mut turrets = world.write::<Turret>();
    let mut parents = world.write::<Parent>();
    let mut commands = world.commands();
    for (entity, turret) in turrets.iter_mut() {
        let Some(parent) = parents.get_mut(entity) else {
            continue;
        };
        let Some(&ship) = transforms.get(parent.entity) else {
            continue;
        };
        let pivot = ship.position + parent.offset.rotate(ship.rotation);
        let facing = heading(ship.rotation + parent.rotation);
        let foes = ships_of(turret.side.foe(), players.entities(), raiders.entities());
        let step = turret.turn_rate * tick.dt;
        let carried = velocities
            .get(parent.entity)
            .map_or(Vec2::ZERO, |velocity| velocity.0);
        let positions = foes
            .iter()
            .filter_map(|&foe| Some(transforms.get(foe)?.position));
        let (turn, sighted) = match nearest(positions, pivot, turret.reach) {
            Some(foe) => {
                let toward = (foe - pivot).normalize_or_zero();
                let aim = allow_for(carried, toward, turret.shot_speed);
                let sighted = facing.dot(aim) > 0.0 && facing.perp_dot(aim).abs() < SIGHTS;
                (turn_toward(facing, aim, step), sighted)
            }
            None => (turn_toward(facing, heading(ship.rotation), step), false),
        };
        parent.rotation = wrap(parent.rotation + turn);
        if turret.cooling {
            continue;
        }
        let ordered = helms.get(parent.entity).is_some_and(|helm| helm.fire);
        if !ordered || (turret.sighted_only && !sighted) {
            continue;
        }
        // It may fire again in the tick its cooldown's timer fires, so that
        // a cooldown of 10 fires every 10 ticks. It has no timer now: only
        // its timer firing ends its cooling.
        turret.cooling = true;
        let reload = Reload {
            turret: Some(entity),
        };
        timers.schedule_in(u64::from(turret.cooldown), reload);
        let rotation = ship.rotation + parent.rotation;
        let aim = heading(rotation);
        let muzzle = pivot + aim * BARREL;
        let mut sprite = art.shot;
        sprite.layer = SHOT_LAYER;
        sprite.blend = SpriteBlend::Additive;
        sprite.color = match turret.side {
            Side::Player => Color::rgb(130, 230, 255),
            Side::Raiders => Color::rgb(255, 140, 60),
        };
        commands
            .spawn()
            .with(Transform {
                position: muzzle,
                rotation,
            })
            .with(sprite)
            .with(Shot {
                side: turret.side,
                velocity: carried + aim * turret.shot_speed,
                ticks: SHOT_TICKS,
                damage: turret.damage,
            });
        play(world, art.shot_sound, muzzle, 0.3);
    }
}

/// Burns each ship's flame, and its trail, as bright as its ship's thrust
/// ahead, and the flame as large: dim at rest, full at full thrust.
pub(crate) fn burn_flames(world: &World, _tick: &Tick) {
    let flames = world.read::<Flame>();
    let parents = world.read::<Parent>();
    let helms = world.read::<Helm>();
    let mut sprites = world.write::<Sprite>();
    let mut trails = world.write::<Trail>();
    for &flame in flames.entities() {
        let thrust = parents
            .get(flame)
            .and_then(|parent| helms.get(parent.entity))
            .map_or(0.0, |helm| helm.thrust.clamp(0.0, 1.0));
        let alpha = (60.0 + 195.0 * thrust).round() as u8;
        if let Some(sprite) = sprites.get_mut(flame) {
            sprite.color.a = alpha;
            sprite.size = Vec2::splat(6.0 + 6.0 * thrust);
        }
        if let Some(trail) = trails.get_mut(flame) {
            trail.color.a = alpha;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turret_aims_off_so_that_its_shots_fly_at_the_foe() {
        // Across: a ship going down at 130 fires to the right at 360.
        let aim = allow_for(Vec2::new(0.0, 130.0), Vec2::new(1.0, 0.0), 360.0);
        let flies = Vec2::new(0.0, 130.0) + aim * 360.0;
        assert!((aim.length() - 1.0).abs() < 1e-6, "{aim:?}");
        assert!(flies.y.abs() < 1e-3 && flies.x > 330.0, "{flies:?}");
        // Along: no need to aim off.
        assert_eq!(
            allow_for(Vec2::new(50.0, 0.0), Vec2::new(1.0, 0.0), 360.0),
            Vec2::new(1.0, 0.0)
        );
        // Too slow to make up for it, or no speed: straight at it.
        let toward = Vec2::new(0.0, -1.0);
        assert_eq!(allow_for(Vec2::new(400.0, 0.0), toward, 360.0), toward);
        assert_eq!(allow_for(Vec2::new(10.0, 0.0), toward, 0.0), toward);
    }

    #[test]
    fn the_nearest_foe_within_reach_is_chosen_the_first_of_two_as_near() {
        let from = Vec2::new(10.0, 0.0);
        let foes = [
            Vec2::new(60.0, 0.0),
            Vec2::new(10.0, 30.0),
            Vec2::new(-20.0, 0.0),
        ];
        assert_eq!(nearest(foes, from, 100.0), Some(Vec2::new(10.0, 30.0)));
        assert_eq!(nearest(foes, from, 29.0), None);
        assert_eq!(nearest(foes, from, 30.0), Some(Vec2::new(10.0, 30.0)));
        let tied = [Vec2::new(10.0, 30.0), Vec2::new(40.0, 0.0)];
        assert_eq!(nearest(tied, from, 100.0), Some(Vec2::new(10.0, 30.0)));
        assert_eq!(nearest([], from, 100.0), None);
    }
}
