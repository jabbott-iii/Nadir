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

//! Weapons: turrets, the shots they fire, and what a shot does to the hull
//! it meets.
//!
//! - A [`Turret`] is a child of its ship (`Parent`), so it goes and turns
//!   with it; `aim_and_fire` turns it, within its ship, toward the nearest
//!   foe in its reach, and fires while its ship's helm says to.
//! - A [`Shot`] has a sprite, drawn added (`SpriteBlend::Additive`), and no
//!   collider: `fly_shots` casts a segment along each tick of its flight
//!   against the collision world, where the engine keeps each ship's hull,
//!   its convex parts turned with it (ADR-0117). So a shot meets a hull's
//!   outline, not a circle round it, and passes through the notches
//!   between its parts. It counts against the sprites' budget, not the
//!   colliders' (`docs/space-fleet-games.md`, Part 2).
//! - A shot that meets a hull sends a [`Hit`], with the part it met and the
//!   point in the ship's own coordinates; `take_hits` takes its damage off
//!   the ship's [`Integrity`], with a spark and a sound, and breaks up a
//!   ship with nothing left.

use nadir::collision::Obstacle;
use nadir::prelude::*;

use crate::art::Art;
use crate::flight::{Helm, heading, turn_toward, wrap};
use crate::raiders::Raider;

/// The collision layers' names, bit by bit: the player's hull's, then the
/// raiders', as the hulls' prefabs name them.
pub(crate) const LAYERS: [&str; 2] = ["Player", "Raiders"];

/// How long a shot flies before it fades out, in ticks.
pub(crate) const SHOT_TICKS: u32 = 50;

/// How far ahead of a turret's pivot its barrel ends, in pixels.
const BARREL: f32 = 7.0;

/// How near to its foe a turret that fires only in its sights must point:
/// the sine of the angle between, about 4.6°.
const SIGHTS: f32 = 0.08;

/// The sprite layers: stars, then flames, hulls, turrets, shots and
/// sparks, and the hulls' bars over them. Each effect drawn added has a
/// layer of its own, as a batch breaks where the blend changes.
pub(crate) const STAR_LAYER: u8 = 0;
pub(crate) const FLAME_LAYER: u8 = 1;
pub(crate) const TURRET_LAYER: u8 = 3;
pub(crate) const SHOT_LAYER: u8 = 4;
pub(crate) const SPARK_LAYER: u8 = 5;
pub(crate) const BAR_LAYER: u8 = 6;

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
        /// The ticks until it may fire again.
        pub(crate) wait: u32,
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
    /// A shot in flight, which `fly_shots` moves and casts.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Shot {
        /// Whose it is: it meets only its foes' hulls.
        pub(crate) side: Side,
        /// Its velocity, in pixels a second.
        pub(crate) velocity: Vec2,
        /// The ticks it has left.
        pub(crate) ticks: u32,
        /// What it takes off the hull it meets.
        pub(crate) damage: f32,
    }
}

impl Component for Shot {}

nadir::scene::reflect_struct! {
    /// What a ship can take before it breaks up.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Integrity {
        /// What is left: at 0 or below, it breaks up.
        pub(crate) points: f32,
        /// What it has whole.
        pub(crate) max: f32,
    }
}

impl Component for Integrity {}

nadir::scene::reflect_struct! {
    /// A glow that fades out: a spark or a piece of a burst. It loses
    /// alpha each tick, in step with its ticks left, grows, and goes.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub(crate) struct Fade {
        /// The ticks it has left.
        pub(crate) ticks: u32,
        /// The ticks it had.
        pub(crate) total: u32,
        /// How much wider it grows each tick, in pixels.
        pub(crate) grow: f32,
    }
}

impl Component for Fade {}

nadir::scene::reflect_struct! {
    /// A ship's engine flame, a child of it, which burns as bright as its
    /// ship's thrust ahead.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct Flame;
}

impl Component for Flame {}

/// A shot meeting a ship's hull: an event of the tick.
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
/// along it meets a foe's hull: then it sends a [`Hit`] and goes. A shot
/// whose ticks run out goes too. It runs after the engine's movement, so
/// the hulls are where this tick left them, turned as they are.
pub(crate) fn fly_shots(world: &World, tick: &Tick) {
    let collisions = world.resource::<Collisions>();
    let mut events = world.resource_mut::<Events<Hit>>();
    let mut shots = world.write::<Shot>();
    let mut transforms = world.write::<Transform>();
    let mut commands = world.commands();
    for (entity, shot) in shots.iter_mut() {
        let Some(from) = transforms.get(entity).map(|transform| transform.position) else {
            continue;
        };
        let to = from + shot.velocity * tick.dt;
        let foes = shot.side.foe().layer();
        let Some(hit) = collisions.world().segment(from, to, foes, None) else {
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
            transform.position = hit.point;
        }
        let Obstacle::Collider(index) = hit.obstacle else {
            continue;
        };
        let ship = collisions.entity(index);
        let Some(placed) = transforms.get(ship).filter(|_| world.is_alive(ship)) else {
            continue;
        };
        events.send(Hit {
            ship,
            part: collisions.part(index),
            point: hit.point,
            local: (hit.point - placed.position).rotate(-placed.rotation),
            damage: shot.damage,
        });
    }
}

/// Takes each of the tick's hits off its ship's integrity, with a spark
/// and a sound where it met, and breaks up a ship that has none left: it
/// and its children go, in a burst of glows and a boom. A ship already
/// broken up this tick takes no more.
pub(crate) fn take_hits(world: &World, _tick: &Tick) {
    let art = *world.resource::<Art>();
    let events = world.resource::<Events<Hit>>();
    let mut broken = Vec::new();
    {
        let mut integrity = world.write::<Integrity>();
        let mut commands = world.commands();
        for hit in events.tick_events() {
            spawn_glow(&mut commands, &art, hit.point, SPARK, 12, 0.6);
            play(world, art.hit_sound, hit.point, 0.5);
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

/// A spark's color, and a burst's.
const SPARK: Color = Color::rgb(255, 230, 160);
const BURST: Color = Color::rgb(255, 150, 70);

/// Despawns `ship` and its children, in a burst of six glows round it and
/// a boom.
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
    spawn_glow(&mut commands, art, at, BURST, 40, 1.0);
    for k in 0..6 {
        let around = heading(k as f32 * std::f32::consts::TAU / 6.0) * 9.0;
        spawn_glow(&mut commands, art, at + around, BURST, 28, 0.5);
    }
    play(world, art.boom_sound, at, 0.8);
}

/// Spawns a glow at `at` in `color`, drawn added, which fades out over
/// `ticks`, growing by `grow` pixels a tick.
fn spawn_glow(
    commands: &mut Commands<'_>,
    art: &Art,
    at: Vec2,
    color: Color,
    ticks: u32,
    grow: f32,
) {
    let mut glow = art.glow;
    glow.color = color;
    glow.layer = SPARK_LAYER;
    glow.blend = SpriteBlend::Additive;
    glow.size = Vec2::splat(10.0);
    commands
        .spawn()
        .with(Transform::at(at))
        .with(glow)
        .with(Fade {
            ticks,
            total: ticks,
            grow,
        });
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

/// Turns each turret within its ship toward the nearest foe in its reach,
/// allowing for its ship's velocity, which its shots carry ([`allow_for`]),
/// or back to its ship's heading with none, by at most its turn rate; then,
/// once it may fire again, fires a shot from its barrel's end while its
/// ship's helm says to, if its foe is in its sights or it need not be. It
/// runs after the engine's movement and its children's offsets, and places
/// each turret from where its ship is now, so a shot leaves the barrel
/// where it is drawn.
pub(crate) fn aim_and_fire(world: &World, tick: &Tick) {
    let art = *world.resource::<Art>();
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
        let foes = match turret.side {
            Side::Player => raiders.entities(),
            Side::Raiders => players.entities(),
        };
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
        // It may fire on the tick its wait runs out, so that a cooldown of
        // 10 fires every 10 ticks.
        turret.wait = turret.wait.saturating_sub(1);
        if turret.wait > 0 {
            continue;
        }
        let ordered = helms.get(parent.entity).is_some_and(|helm| helm.fire);
        if !ordered || (turret.sighted_only && !sighted) {
            continue;
        }
        turret.wait = turret.cooldown;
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

/// Burns each ship's flame as bright and as large as its ship's thrust
/// ahead: dim at rest, full at full thrust.
pub(crate) fn burn_flames(world: &World, _tick: &Tick) {
    let flames = world.read::<Flame>();
    let parents = world.read::<Parent>();
    let helms = world.read::<Helm>();
    let mut sprites = world.write::<Sprite>();
    for &flame in flames.entities() {
        let thrust = parents
            .get(flame)
            .and_then(|parent| helms.get(parent.entity))
            .map_or(0.0, |helm| helm.thrust.clamp(0.0, 1.0));
        if let Some(sprite) = sprites.get_mut(flame) {
            sprite.color.a = (60.0 + 195.0 * thrust).round() as u8;
            sprite.size = Vec2::splat(6.0 + 6.0 * thrust);
        }
    }
}

/// Fades each glow by a tick: its alpha in step with its ticks left, its
/// size grown, and it gone once they run out.
pub(crate) fn fade(world: &World, _tick: &Tick) {
    let mut fades = world.write::<Fade>();
    let mut sprites = world.write::<Sprite>();
    let mut commands = world.commands();
    for (entity, fade) in fades.iter_mut() {
        fade.ticks = fade.ticks.saturating_sub(1);
        if fade.ticks == 0 {
            commands.despawn(entity);
            continue;
        }
        if let Some(sprite) = sprites.get_mut(entity) {
            sprite.color.a = (255.0 * fade.ticks as f32 / fade.total.max(1) as f32).round() as u8;
            sprite.size += Vec2::splat(fade.grow);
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
